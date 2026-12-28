// drop ranges: removes every SSTable whose keys all lie inside one of the given key ranges.
// how a session is deleted: every import is a bulk load, and a bulk load starts a new file
// whenever the key's first split_prefix_len bytes change, so a session's keys sit in files of
// their own (md/BULK_LOAD.md). the store knows nothing about sessions: the caller (racedata)
// says which ranges make one
//
//   let info = store.drop_ranges(&[(start, end), ...])?;   // [start, end): end exclusive
//
// all or nothing: every file goes in one manifest save, or nothing changes. refused when a file
// sticks out of the ranges, or when writes in the ranges are still in a memtable
use std::sync::{Arc, MutexGuard};

use crate::manifest::{Manifest, SstMeta, sst_file_name};
use crate::memtable::Memtable;

use super::{
    LiveSst, State, Store, StoreError, WalState, check_writable, lock, remove_sstable_files,
};

pub use super::error::DropError;

// what a drop removed
#[derive(Debug, Clone, PartialEq)]
pub struct DropInfo {
    pub files: usize,
    pub bytes: u64,
}

// the steps of a drop, in order. tests stop after one of them to act out a crash there
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub(crate) enum DropStep {
    SaveManifest,
    Install,
    DeleteFiles,
}

// where an SSTable sits against the ranges
#[derive(Debug, PartialEq)]
enum Place {
    // every key inside one range: dropped
    Inside,
    // no key in any range: kept
    Outside,
    // some keys in a range, some not: the whole drop is refused
    Straddles,
}

impl Store {
    pub fn drop_ranges(&self, ranges: &[(Vec<u8>, Vec<u8>)]) -> Result<DropInfo, StoreError> {
        self.drop_ranges_until(ranges, DropStep::DeleteFiles)
    }

    pub(crate) fn drop_ranges_until(
        &self,
        ranges: &[(Vec<u8>, Vec<u8>)],
        last_step: DropStep,
    ) -> Result<DropInfo, StoreError> {
        if ranges.iter().any(|(start, end)| start >= end) {
            return Err(DropError::EmptyRange.into());
        }

        // held until the files are out of the live list: no put or ingest can land in the
        // ranges between the checks and the install. Manifest too, from the checks on: a
        // compaction swaps its files under Manifest, so the files picked here are still the
        // live ones at the save. lock order WAL -> Manifest -> State (rule 1)
        let wal: MutexGuard<'_, WalState> = lock(&self.inner.wal)?;
        let mut manifest: MutexGuard<'_, Manifest> = lock(&self.inner.manifest)?;
        let dropped: Vec<Arc<LiveSst>> = {
            let state: MutexGuard<'_, State> = lock(&self.inner.state)?;
            check_writable(&state)?;
            if unflushed(&state, ranges) {
                return Err(DropError::Unflushed.into());
            }
            let mut dropped: Vec<Arc<LiveSst>> = Vec::new();
            for live in state.levels.iter().flatten() {
                match place(&live.meta, ranges) {
                    Place::Inside => dropped.push(live.clone()),
                    Place::Outside => {}
                    Place::Straddles => return Err(DropError::Straddles.into()),
                }
            }
            dropped
        };
        let info: DropInfo = DropInfo {
            files: dropped.len(),
            bytes: dropped.iter().map(|sst| sst.meta.file_size).sum(),
        };
        if dropped.is_empty() {
            return Ok(info);
        }

        {
            let mut next: Manifest = manifest.clone();
            next.sstables.retain(|meta| !is_dropped(&dropped, meta));
            if let Err(error) = next.save(&self.inner.dir) {
                // same as a failed flush save: the new manifest may be on disk already. fail
                // the store, a reopen sorts it out (an unlisted file is deleted at open)
                drop(manifest);
                self.inner.mark_failed();
                return Err(error.into());
            }
            *manifest = next;
        }
        if last_step == DropStep::SaveManifest {
            return Ok(info);
        }

        {
            let mut state: MutexGuard<'_, State> = lock(&self.inner.state)?;
            for files in state.levels.iter_mut() {
                files.retain(|live| !is_dropped(&dropped, &live.meta));
            }
            self.inner.state_changed.notify_all();
        }
        drop(manifest);
        drop(wal);
        if last_step == DropStep::Install {
            return Ok(info);
        }

        // after the locks: a get still holding one of these reads on from its open file
        for sst in &dropped {
            remove_sstable_files(&self.inner.dir.join(sst_file_name(sst.meta.file_number)));
        }
        Ok(info)
    }
}

fn is_dropped(dropped: &[Arc<LiveSst>], meta: &SstMeta) -> bool {
    dropped
        .iter()
        .any(|sst| sst.meta.file_number == meta.file_number)
}

// any key (put or delete) in the ranges still in a memtable
fn unflushed(state: &State, ranges: &[(Vec<u8>, Vec<u8>)]) -> bool {
    let in_memtable = |memtable: &Memtable| {
        ranges
            .iter()
            .any(|(start, end)| memtable.range(start, end).next().is_some())
    };
    in_memtable(&state.active)
        || state
            .frozen
            .iter()
            .any(|slot| in_memtable(&slot.frozen.memtable))
}

// a file's keys are first_key..=last_key. inside: all of them in one range [start, end)
fn place(meta: &SstMeta, ranges: &[(Vec<u8>, Vec<u8>)]) -> Place {
    let first: &[u8] = &meta.first_key;
    let last: &[u8] = &meta.last_key;
    let mut touches: bool = false;
    for (start, end) in ranges {
        if start.as_slice() <= first && last < end.as_slice() {
            return Place::Inside;
        }
        if first < end.as_slice() && start.as_slice() <= last {
            touches = true;
        }
    }
    if touches {
        Place::Straddles
    } else {
        Place::Outside
    }
}

#[cfg(test)]
mod tests;
