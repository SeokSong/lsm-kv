// compaction: moves SSTables down the levels so a get reads L0 plus at most one file per
// deeper level, and drops old versions and tombstones nobody can see anymore.
// md/COMPACTION.md has the design
//
//   store.compact_once()?   // one step: Some(what it did), None when nothing needs it
//   store.compact_now()?    // steps until nothing needs it
//
// LevelDB style: L0 -> L1 once L0 has l0_trigger files, L(n) -> L(n+1) once a level is over
// its size target. one compaction at a time (the compaction lock). never takes the WAL lock
// (rule 11), nobody waits for it (rule 12). with compaction.auto (the default) the
// compaction thread runs compact_once whenever a level needs it
//
// one compaction, in steps (CompactStep):
// 1. write the outputs (tmp, fsync, rename, fsync dir) and open them, no lock held.
//    a trivial move writes nothing: the files only change level
// 2. the manifest: inputs out, outputs in. a crash before this deletes the outputs at open,
//    a crash after it deletes the inputs at open
// 3. the live lists, under State, still holding Manifest so no drop or ingest checks against
//    a half-done swap
// 4. delete the inputs. a get still reading one holds its Arc, an unlinked open file stays
//    readable
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

use crate::config::CompactionConfig;
use crate::manifest::{BOTTOM_LEVEL, LEVELS, Manifest, SstMeta, sst_file_name};
use crate::merge::{Source, merge};
use crate::sstable::{SstInfo, SstWriter};
use crate::wal::{Op, Record};

use super::{
    Inner, LiveSst, State, Store, StoreError, check_writable, insert_sst, lock, open_sstable,
    prefix, remove_sstable_files,
};

// picks per compact_once when the files keep changing under it
const MAX_PICKS: usize = 3;

// what one compaction did
#[derive(Debug, Clone, PartialEq)]
pub struct CompactionInfo {
    pub from_level: u8,
    pub to_level: u8,
    // the files only changed level in the manifest, nothing was read or written
    pub trivial_move: bool,
    // files from both levels
    pub input_files: usize,
    // 0 when every entry was a tombstone that could go
    pub output_files: usize,
    pub bytes_read: u64,
    pub bytes_written: u64,
    // tombstones left out because no deeper file can hold an older value for their key
    pub tombstones_dropped: usize,
}

// the steps of a compaction, in order. tests stop after one of them to act out a crash there
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub(crate) enum CompactStep {
    WriteOutputs,
    SaveManifest,
    Install,
    DeleteInputs,
}

// kept between compactions, behind the compaction lock: where each level's next
// size-triggered pick starts, so every file gets its turn (LevelDB's compact pointer)
pub(super) struct Cursor {
    // per level: the last key of the file compacted last time
    after: Vec<Option<Vec<u8>>>,
}

impl Cursor {
    pub(super) fn new() -> Cursor {
        Cursor {
            after: vec![None; LEVELS],
        }
    }
}

// one compaction, picked from a snapshot of the live lists
struct Plan {
    from_level: u8,
    to_level: u8,
    // from from_level and to_level, the files the merge reads (or the trivial move moves)
    inputs: Vec<Arc<LiveSst>>,
    trivial_move: bool,
    // every level below to_level, for the tombstone rule
    deeper: Vec<Vec<Arc<LiveSst>>>,
}

impl Store {
    pub fn compact_once(&self) -> Result<Option<CompactionInfo>, StoreError> {
        self.compact_once_until(CompactStep::DeleteInputs)
    }

    // compacts until no level needs it. every step is in the returned list, in order
    pub fn compact_now(&self) -> Result<Vec<CompactionInfo>, StoreError> {
        let mut done: Vec<CompactionInfo> = Vec::new();
        while let Some(info) = self.compact_once()? {
            done.push(info);
        }
        Ok(done)
    }

    pub(crate) fn compact_once_until(
        &self,
        last_step: CompactStep,
    ) -> Result<Option<CompactionInfo>, StoreError> {
        self.inner.compact_once_until(last_step)
    }
}

impl Inner {
    fn compact_once_until(
        &self,
        last_step: CompactStep,
    ) -> Result<Option<CompactionInfo>, StoreError> {
        let mut cursor: MutexGuard<'_, Cursor> = lock(&self.compaction)?;
        // a conflict needs a drop or an ingest in the few ms the outputs take to write, so a
        // fresh pick almost always works. bounded anyway: a pick that keeps conflicting with the
        // files as they are is a bug, and spinning on it would hold the compaction lock forever
        for _ in 0..MAX_PICKS {
            let plan: Option<Plan> = {
                let state: MutexGuard<'_, State> = lock(&self.state)?;
                check_writable(&state)?;
                pick(&state, &self.config.compaction, &mut cursor)
            };
            let Some(plan) = plan else {
                return Ok(None);
            };
            // None: a drop or an ingest changed the files while the outputs were written.
            // nothing was listed, pick again from the files as they are now
            if let Some(info) = self.run_compaction(&plan, last_step)? {
                return Ok(Some(info));
            }
        }
        Ok(None)
    }

    // the compaction thread: compacts while a level needs it, sleeps on the State condvar
    // otherwise. the flush thread wakes it (a new L0 file), close stops it after the
    // compaction it's in. a failed compaction changes nothing: tried again after a backoff,
    // after max_attempts failures in a row not before the next flush. never takes the WAL
    // lock (rule 11), nobody waits for it (rule 12)
    pub(super) fn compaction_loop(&self) {
        let config: &CompactionConfig = &self.config.compaction;
        let mut failures: u32 = 0;
        // paused after too many failures: the flush count then, a later flush resumes it
        let mut paused_at: Option<u64> = None;
        // the last try found nothing to do: wait for something to change before the next
        let mut idle: bool = false;
        loop {
            if !self.wait_for_compaction_work(&mut paused_at, idle) {
                return;
            }
            match self.compact_once_until(CompactStep::DeleteInputs) {
                Ok(Some(_)) => {
                    failures = 0;
                    idle = false;
                }
                // nothing to do, or the picks kept conflicting with a drop or an ingest
                Ok(None) => idle = true,
                // the store failed or is closing
                Err(StoreError::Failed | StoreError::Closed) => return,
                Err(_) => {
                    self.stats
                        .failed_compaction_attempts
                        .fetch_add(1, Ordering::Relaxed);
                    failures += 1;
                    if failures >= config.max_attempts {
                        failures = 0;
                        paused_at = Some(self.stats.flushes.load(Ordering::SeqCst));
                    } else {
                        // 100, 200 ms with the default config
                        let backoff: Duration = Duration::from_millis(
                            config
                                .retry_backoff_ms
                                .saturating_mul(1 << (failures - 1).min(16)),
                        );
                        if !self.sleep_unless_closing(backoff) {
                            return;
                        }
                    }
                }
            }
        }
    }

    // sleeps until a level needs compacting (and the thread isn't paused). after an idle try,
    // only once something changed. false: stop, the store failed or is closing
    fn wait_for_compaction_work(&self, paused_at: &mut Option<u64>, idle: bool) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let mut woken: bool = !idle;
        loop {
            if state.failed || state.closing {
                return false;
            }
            // flushes is counted under State, so this can't miss the flush that resumes it
            if paused_at.is_some_and(|at| self.stats.flushes.load(Ordering::SeqCst) > at) {
                *paused_at = None;
            }
            if woken && paused_at.is_none() && pick_level(&state, &self.config.compaction).is_some()
            {
                return true;
            }
            state = match self.state_changed.wait(state) {
                Ok(state) => state,
                Err(_) => return false,
            };
            woken = true;
        }
    }

    // false if the store failed or started closing meanwhile
    fn sleep_unless_closing(&self, duration: Duration) -> bool {
        let until: Instant = Instant::now() + duration;
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        loop {
            if state.failed || state.closing {
                return false;
            }
            let now: Instant = Instant::now();
            if now >= until {
                return true;
            }
            state = match self.state_changed.wait_timeout(state, until - now) {
                Ok((state, _)) => state,
                Err(_) => return false,
            };
        }
    }
}

impl Inner {
    fn run_compaction(
        &self,
        plan: &Plan,
        last_step: CompactStep,
    ) -> Result<Option<CompactionInfo>, StoreError> {
        let mut info: CompactionInfo = CompactionInfo {
            from_level: plan.from_level,
            to_level: plan.to_level,
            trivial_move: plan.trivial_move,
            input_files: plan.inputs.len(),
            output_files: 0,
            bytes_read: 0,
            bytes_written: 0,
            tombstones_dropped: 0,
        };

        // 1. what goes in. a trivial move: the same files, same readers, at the next level
        let outputs: Vec<Arc<LiveSst>> = if plan.trivial_move {
            plan.inputs
                .iter()
                .map(|input| {
                    let mut meta: SstMeta = input.meta.clone();
                    meta.level = plan.to_level;
                    Arc::new(LiveSst {
                        meta,
                        reader: input.reader.clone(),
                    })
                })
                .collect()
        } else {
            let mut written: Vec<PathBuf> = Vec::new();
            match self.write_outputs(plan, &mut written, &mut info) {
                Ok(outputs) => outputs,
                Err(error) => {
                    // nothing lists these files, the store is as it was
                    for path in &written {
                        remove_sstable_files(path);
                    }
                    return Err(error);
                }
            }
        };
        if !plan.trivial_move {
            info.output_files = outputs.len();
            info.bytes_read = plan.inputs.iter().map(|sst| sst.meta.file_size).sum();
            info.bytes_written = outputs.iter().map(|sst| sst.meta.file_size).sum();
        }
        if last_step == CompactStep::WriteOutputs {
            return Ok(Some(info));
        }

        #[cfg(test)]
        self.hooks.before_compaction_swap();

        // 2. the manifest. held through step 3: drop and ingest check the levels under it
        let mut manifest: MutexGuard<'_, Manifest> = lock(&self.manifest)?;
        if lock(&self.state)?.failed {
            drop(manifest);
            self.discard(plan, &outputs);
            return Err(StoreError::Failed);
        }
        if !still_valid(&manifest, plan, &outputs) {
            drop(manifest);
            self.discard(plan, &outputs);
            return Ok(None);
        }
        let mut next: Manifest = manifest.clone();
        next.sstables.retain(|meta| !is_input(plan, meta));
        next.sstables
            .extend(outputs.iter().map(|sst| sst.meta.clone()));
        if let Err(error) = next.save(&self.dir) {
            // same as a failed flush save: the new manifest may be on disk already. fail the
            // store, a reopen sorts it out (unlisted files are deleted at open)
            drop(manifest);
            self.mark_failed();
            return Err(error.into());
        }
        *manifest = next;
        if last_step == CompactStep::SaveManifest {
            return Ok(Some(info));
        }

        // 3. reads switch from the inputs to the outputs in one step
        {
            let mut state: MutexGuard<'_, State> = lock(&self.state)?;
            for files in state.levels.iter_mut() {
                files.retain(|live| !is_input(plan, &live.meta));
            }
            for sst in &outputs {
                insert_sst(&mut state.levels, sst.clone());
            }
        }
        drop(manifest);
        self.stats.compactions.fetch_add(1, Ordering::Relaxed);
        if plan.trivial_move {
            self.stats.trivial_moves.fetch_add(1, Ordering::Relaxed);
        }
        self.stats
            .compaction_bytes_read
            .fetch_add(info.bytes_read, Ordering::Relaxed);
        self.stats
            .compaction_bytes_written
            .fetch_add(info.bytes_written, Ordering::Relaxed);
        if last_step == CompactStep::Install {
            return Ok(Some(info));
        }

        // 4. the inputs' files. a trivial move kept them, they're the outputs now
        if !plan.trivial_move {
            for input in &plan.inputs {
                remove_sstable_files(&self.dir.join(sst_file_name(input.meta.file_number)));
            }
        }
        Ok(Some(info))
    }

    // merges the inputs into new files at to_level: the newest version of each key, a
    // tombstone only if an older value may sit below. a new file whenever namespace + session
    // change or the file is full, same as bulk load, so sessions never share a file
    fn write_outputs(
        &self,
        plan: &Plan,
        written: &mut Vec<PathBuf>,
        info: &mut CompactionInfo,
    ) -> Result<Vec<Arc<LiveSst>>, StoreError> {
        let sources: Vec<Source<'_>> = plan
            .inputs
            .iter()
            .map(|sst| Box::new(sst.reader.iter()) as Source<'_>)
            .collect();
        let target_bytes: usize = self.config.sstable.target_file_bytes;
        let split_len: usize = self.config.sstable.split_prefix_len;

        let mut outputs: Vec<Arc<LiveSst>> = Vec::new();
        let mut current: Option<(u64, SstWriter, usize)> = None;
        let mut last_key: Option<Vec<u8>> = None;
        for item in merge(sources) {
            let record: Record = item?;
            if matches!(record.op, Op::Delete) && !plan.deeper_may_hold(&record.key) {
                info.tombstones_dropped += 1;
                continue;
            }

            let new_prefix: bool = last_key
                .as_ref()
                .is_some_and(|last| prefix(last, split_len) != prefix(&record.key, split_len));
            let full: bool = current
                .as_ref()
                .is_some_and(|(_, _, bytes)| *bytes >= target_bytes);
            if (new_prefix || full)
                && let Some((file_number, writer, _)) = current.take()
            {
                outputs.push(self.finish_output(file_number, writer, plan.to_level)?);
            }

            if current.is_none() {
                #[cfg(test)]
                self.hooks.before_compaction_output()?;
                let file_number: u64 = lock(&self.manifest)?.new_file_number();
                let path: PathBuf = self.dir.join(sst_file_name(file_number));
                written.push(path.clone());
                let writer: SstWriter = SstWriter::create(&path, &self.config.sstable)?;
                current = Some((file_number, writer, 0));
            }
            let (_, writer, bytes) = current.as_mut().unwrap();
            *bytes += record.key.len()
                + match &record.op {
                    Op::Put { value } => value.len(),
                    Op::Delete => 0,
                };
            writer.add(&record.key, record.seq, &record.op)?;
            last_key = Some(record.key);
        }
        if let Some((file_number, writer, _)) = current.take() {
            outputs.push(self.finish_output(file_number, writer, plan.to_level)?);
        }
        Ok(outputs)
    }

    fn finish_output(
        &self,
        file_number: u64,
        writer: SstWriter,
        level: u8,
    ) -> Result<Arc<LiveSst>, StoreError> {
        let info: SstInfo = writer.finish()?;
        let mut meta: SstMeta = SstMeta::new(file_number, &info);
        meta.level = level;
        Ok(Arc::new(open_sstable(&self.dir, meta)?))
    }

    // a compaction that won't be listed: its own files go, a trivial move has none
    fn discard(&self, plan: &Plan, outputs: &[Arc<LiveSst>]) {
        if !plan.trivial_move {
            for sst in outputs {
                remove_sstable_files(&self.dir.join(sst_file_name(sst.meta.file_number)));
            }
        }
    }
}

impl Plan {
    // could a file below to_level hold an older value for this key. if not, a tombstone for
    // it has nothing left to hide and can go (LevelDB's rule). by key range, so a file that
    // only might hold the key keeps the tombstone too
    fn deeper_may_hold(&self, key: &[u8]) -> bool {
        self.deeper.iter().any(|files| {
            let i: usize = files.partition_point(|sst| sst.meta.last_key.as_slice() < key);
            files.get(i).is_some_and(|sst| sst.meta.holds(key))
        })
    }
}

// the level that needs it most, or None. L0 scores its file count against l0_trigger,
// L1..L5 their bytes against their size target. L6 is the bottom, never compacted
fn pick_level(state: &State, config: &CompactionConfig) -> Option<usize> {
    let mut best: Option<(f64, usize)> = None;

    let l0_score: f64 = state.levels[0].len() as f64 / config.l0_trigger as f64;
    if l0_score >= 1.0 && !movable_l0(state).is_empty() {
        best = Some((l0_score, 0));
    }
    for (level, files) in state
        .levels
        .iter()
        .enumerate()
        .take(BOTTOM_LEVEL as usize)
        .skip(1)
    {
        let bytes: u64 = files.iter().map(|sst| sst.meta.file_size).sum();
        let score: f64 = bytes as f64 / level_target(config, level) as f64;
        if score > 1.0 && best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, level));
        }
    }
    best.map(|(_, level)| level)
}

// what to compact from the level that needs it most, or None
fn pick(state: &State, config: &CompactionConfig, cursor: &mut Cursor) -> Option<Plan> {
    let from: usize = pick_level(state, config)?;
    let sources: Vec<Arc<LiveSst>> = if from == 0 {
        movable_l0(state)
    } else {
        vec![next_in_turn(&state.levels[from], &mut cursor.after[from])]
    };
    Some(plan(state, from, sources))
}

// L0 files a compaction may take, oldest ones only (rule 13): none newer than the oldest
// frozen memtable still waiting to flush. a retried, older memtable could otherwise land in
// L0 after newer data moved to L1, and a get (L0 before L1) would return the older value.
// all of them, never some: L0 files may overlap, an older one left behind would sit above
// newer data in L1
fn movable_l0(state: &State) -> Vec<Arc<LiveSst>> {
    let waiting: Option<u64> = state
        .frozen
        .iter()
        .filter_map(|slot| slot.frozen.memtable.min_seq())
        .min();
    state.levels[0]
        .iter()
        .filter(|sst| waiting.is_none_or(|min_seq| sst.meta.max_seq < min_seq))
        .cloned()
        .collect()
}

// L1: level1_bytes, each level below level_ratio times the one above
fn level_target(config: &CompactionConfig, level: usize) -> u64 {
    let mut target: u64 = config.level1_bytes;
    for _ in 1..level {
        target = target.saturating_mul(config.level_ratio);
    }
    target
}

// the first file past the cursor, wrapping around to the first file of the level
fn next_in_turn(files: &[Arc<LiveSst>], after: &mut Option<Vec<u8>>) -> Arc<LiveSst> {
    let i: usize = match after {
        Some(key) => files.partition_point(|sst| sst.meta.first_key <= *key),
        None => 0,
    };
    let sst: Arc<LiveSst> = files.get(i).unwrap_or(&files[0]).clone();
    *after = Some(sst.meta.last_key.clone());
    sst
}

// the sources plus every file in the next level inside their key span. the whole span, not
// each file's own range: the merged outputs cover the span, a file left in a gap between two
// sources would overlap them
fn plan(state: &State, from: usize, sources: Vec<Arc<LiveSst>>) -> Plan {
    let to: usize = from + 1;
    let first: &[u8] = sources
        .iter()
        .map(|sst| sst.meta.first_key.as_slice())
        .min()
        .unwrap();
    let last: &[u8] = sources
        .iter()
        .map(|sst| sst.meta.last_key.as_slice())
        .max()
        .unwrap();
    let below: Vec<Arc<LiveSst>> = state.levels[to]
        .iter()
        .filter(|sst| {
            sst.meta.first_key.as_slice() <= last && first <= sst.meta.last_key.as_slice()
        })
        .cloned()
        .collect();

    // nothing below to merge with and the sources don't overlap each other: they can just
    // change level (with session-split files this is the common case)
    let sources_apart: bool = sources
        .iter()
        .enumerate()
        .all(|(i, a)| sources[i + 1..].iter().all(|b| !a.meta.overlaps(&b.meta)));
    let trivial_move: bool = below.is_empty() && sources_apart;

    let mut inputs: Vec<Arc<LiveSst>> = sources;
    inputs.extend(below);
    Plan {
        from_level: from as u8,
        to_level: to as u8,
        inputs,
        trivial_move,
        deeper: state.levels[to + 1..].to_vec(),
    }
}

// checked under the manifest lock right before the save. the outputs were written with no
// lock held, a drop or an ingest may have run meanwhile:
// - a drop removed an input: listing the outputs would bring the dropped keys back
// - an ingest put a file into to_level where the outputs go: the level would overlap
fn still_valid(manifest: &Manifest, plan: &Plan, outputs: &[Arc<LiveSst>]) -> bool {
    let inputs_listed: bool = plan.inputs.iter().all(|input| {
        manifest
            .sstables
            .iter()
            .any(|meta| meta.file_number == input.meta.file_number)
    });
    let level_clear: bool = manifest
        .sstables
        .iter()
        .filter(|meta| meta.level == plan.to_level && !is_input(plan, meta))
        .all(|meta| outputs.iter().all(|out| !out.meta.overlaps(meta)));
    inputs_listed && level_clear
}

fn is_input(plan: &Plan, meta: &SstMeta) -> bool {
    plan.inputs
        .iter()
        .any(|input| input.meta.file_number == meta.file_number)
}

#[cfg(test)]
mod tests;
