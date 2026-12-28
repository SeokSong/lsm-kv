use super::*;
use crate::config::{CompactionConfig, Config};
use crate::manifest::{LEVELS, MANIFEST_FILE_NAME};
use crate::sstable::SstWriter;
use crate::store::{FlushStep, Frozen, StoreStats, WalState};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

// 12-byte telemetry key: namespace | session (4) | car (2) | lap (2) | sector | seq (2).
// split_prefix_len 5 = namespace + session
fn key(namespace: u8, session: u32, lap: u16, sector: u8) -> Vec<u8> {
    let mut key: Vec<u8> = vec![namespace];
    key.extend_from_slice(&session.to_be_bytes());
    key.extend_from_slice(&1u16.to_be_bytes());
    key.extend_from_slice(&lap.to_be_bytes());
    key.push(sector);
    key.extend_from_slice(&1u16.to_be_bytes());
    key
}

// every sector of laps 1..=laps
fn session_keys(namespace: u8, session: u32, laps: u16) -> Vec<Vec<u8>> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for lap in 1..=laps {
        for sector in 1..=3 {
            keys.push(key(namespace, session, lap, sector));
        }
    }
    keys
}

// [start, end) holding every key of one session in one namespace
fn session_range(namespace: u8, session: u32) -> (Vec<u8>, Vec<u8>) {
    let mut start: Vec<u8> = vec![namespace];
    start.extend_from_slice(&session.to_be_bytes());
    let mut end: Vec<u8> = vec![namespace];
    end.extend_from_slice(&(session + 1).to_be_bytes());
    (start, end)
}

fn config(compaction: CompactionConfig) -> Config {
    Config {
        compaction,
        ..Config::default()
    }
}

// L0 -> L1 at 4 files, levels never over their target
fn l0_only() -> CompactionConfig {
    CompactionConfig {
        l0_trigger: 4,
        level1_bytes: u64::MAX / 1024,
        level_ratio: 10,
        ..CompactionConfig::default()
    }
}

// every level L1..L5 with a file in it is over its target, L0 never triggers
fn sizes_only() -> CompactionConfig {
    CompactionConfig {
        l0_trigger: 1000,
        level1_bytes: 1,
        level_ratio: 2,
        ..CompactionConfig::default()
    }
}

// no flush thread: flush() makes exactly one L0 file per call
fn open(dir: &Path, config: Config) -> Store {
    Store::open_with(dir, config, false).unwrap()
}

// the active memtable becomes an L0 file
fn flush(store: &Store) {
    {
        let mut wal: MutexGuard<'_, WalState> = store.inner.wal.lock().unwrap();
        store.inner.swap(&mut wal).unwrap();
    }
    let frozen: Arc<Frozen> = store.inner.state.lock().unwrap().frozen[0].frozen.clone();
    if let Err(failure) = store.inner.run_flush(&frozen, FlushStep::Install) {
        panic!("flush failed: {:?}", failure.error);
    }
}

fn put_all(store: &Store, keys: &[Vec<u8>], value: &[u8]) {
    for key in keys {
        store.put(key.clone(), value.to_vec()).unwrap();
    }
}

fn assert_values(store: &Store, keys: &[Vec<u8>], value: &[u8]) {
    for key in keys {
        assert_eq!(store.get(key).unwrap(), Some(value.to_vec()), "key {key:?}");
    }
}

fn assert_missing(store: &Store, keys: &[Vec<u8>]) {
    for key in keys {
        assert_eq!(store.get(key).unwrap(), None, "key {key:?}");
    }
}

fn put_op(value: &[u8]) -> Op {
    Op::Put {
        value: value.to_vec(),
    }
}

// one SSTable of a hand-made store: its level, and its entries in key order
type PlannedSst = (u8, Vec<(Vec<u8>, u64, Op)>);

// writes the SSTables and a manifest listing them at the given levels, then opens the store.
// file numbers are 1, 2, 3... in the order given
fn open_planned(dir: &Path, config: Config, planned: Vec<PlannedSst>) -> Store {
    let mut manifest: Manifest = Manifest::new();
    for (level, entries) in planned {
        let file_number: u64 = manifest.new_file_number();
        let path: PathBuf = dir.join(sst_file_name(file_number));
        let mut writer: SstWriter = SstWriter::create(&path, &config.sstable).unwrap();
        for (key, seq, op) in &entries {
            writer.add(key, *seq, op).unwrap();
        }
        let info: SstInfo = writer.finish().unwrap();
        let mut meta: SstMeta = SstMeta::new(file_number, &info);
        meta.level = level;
        manifest.last_seq = manifest.last_seq.max(meta.max_seq);
        manifest.sstables.push(meta);
    }
    manifest.save(dir).unwrap();
    open(dir, config)
}

fn manifest_of(store: &Store) -> Manifest {
    store.inner.manifest.lock().unwrap().clone()
}

// file numbers per level, as the store reads them
fn files_by_level(store: &Store) -> Vec<Vec<u64>> {
    let state: MutexGuard<'_, State> = store.inner.state.lock().unwrap();
    state
        .levels
        .iter()
        .map(|files| files.iter().map(|sst| sst.meta.file_number).collect())
        .collect()
}

// entries of every SSTable in one level, in key order
fn entries_in_level(store: &Store, level: usize) -> Vec<Vec<Record>> {
    let state: MutexGuard<'_, State> = store.inner.state.lock().unwrap();
    state.levels[level]
        .iter()
        .map(|sst| sst.reader.iter().map(Result::unwrap).collect())
        .collect()
}

// .sst and .tmp files in the directory
fn sst_files_on_disk(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            let name: String = entry.as_ref().unwrap().file_name().to_string_lossy().into();
            name.ends_with(".sst") || name.ends_with(".tmp")
        })
        .count()
}

// four L0 files of session 1 (laps 1-3), all overlapping, value [i] in file i
fn four_overlapping_l0_files(store: &Store) -> Vec<Vec<u8>> {
    let keys: Vec<Vec<u8>> = session_keys(0x01, 1, 3);
    for i in 0..4u8 {
        put_all(store, &keys, &[i]);
        flush(store);
    }
    keys
}

// ---- when ----

#[test]
fn a_new_store_has_nothing_to_compact() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), Config::default());

    assert_eq!(store.compact_once().unwrap(), None);
    assert_eq!(store.compact_now().unwrap(), vec![]);
}

#[test]
fn level_0_below_the_trigger_is_left_alone() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = session_keys(0x01, 1, 3);
    for i in 0..3u8 {
        put_all(&store, &keys, &[i]);
        flush(&store);
    }

    assert_eq!(store.compact_once().unwrap(), None);
    assert_eq!(store.level_counts(), vec![3, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_level_within_its_target_is_left_alone() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_planned(
        dir.path(),
        config(l0_only()),
        vec![(2, vec![(key(0x01, 1, 1, 1), 1, put_op(b"a"))])],
    );

    assert_eq!(store.compact_once().unwrap(), None);
}

#[test]
fn the_bottom_level_is_never_compacted() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![(BOTTOM_LEVEL, vec![(key(0x01, 1, 1, 1), 1, put_op(b"a"))])],
    );

    assert_eq!(store.compact_once().unwrap(), None);
}

// ---- level 0 into level 1 ----

#[test]
fn level_0_at_the_trigger_merges_into_level_1() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!(info.from_level, 0);
    assert_eq!(info.to_level, 1);
    assert!(!info.trivial_move);
    assert_eq!(info.input_files, 4);
    assert_eq!(info.output_files, 1);
    assert!(info.bytes_read > info.bytes_written);
    assert_eq!(store.level_counts(), vec![0, 1, 0, 0, 0, 0, 0]);
    // the newest version of every key, the three older ones are gone
    assert_values(&store, &keys, &[3]);
    let entries: Vec<Vec<Record>> = entries_in_level(&store, 1);
    assert_eq!(entries[0].len(), keys.len());
    assert!(
        manifest_of(&store)
            .sstables
            .iter()
            .all(|sst| sst.level == 1)
    );
}

#[test]
fn compacted_files_keep_their_seqs() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    let last_seq: u64 = store.last_seq();

    store.compact_once().unwrap().unwrap();

    let entries: Vec<Record> = entries_in_level(&store, 1).remove(0);
    // the last file's writes were the last keys.len() seqs, in key order
    let first_of_last_file: u64 = last_seq - keys.len() as u64 + 1;
    let seqs: Vec<u64> = entries.iter().map(|record| record.seq).collect();
    assert_eq!(seqs, (first_of_last_file..=last_seq).collect::<Vec<u64>>());
    assert_eq!(manifest_of(&store).last_seq, last_seq);
}

#[test]
fn level_0_files_apart_from_each_other_move_without_a_rewrite() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    for session in 1..=4 {
        put_all(&store, &session_keys(0x01, session, 2), b"v");
        flush(&store);
    }
    let before: Vec<u64> = files_by_level(&store)[0].clone();

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert!(info.trivial_move);
    assert_eq!(info.input_files, 4);
    assert_eq!((info.bytes_read, info.bytes_written), (0, 0));
    // the same files, now in L1 in key order (L0 had them newest first)
    let mut moved: Vec<u64> = before;
    moved.reverse();
    assert_eq!(files_by_level(&store)[1], moved);
    assert_eq!(sst_files_on_disk(dir.path()), 4);
    for session in 1..=4 {
        assert_values(&store, &session_keys(0x01, session, 2), b"v");
    }
}

#[test]
fn level_1_files_in_the_way_are_merged_too() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_planned(
        dir.path(),
        config(l0_only()),
        vec![
            // L1: laps 1-2 of session 1 (old), session 9 (not in the way)
            (
                1,
                vec![
                    (key(0x01, 1, 1, 1), 1, put_op(b"old")),
                    (key(0x01, 1, 2, 1), 2, put_op(b"old")),
                ],
            ),
            (1, vec![(key(0x01, 9, 1, 1), 3, put_op(b"nine"))]),
        ],
    );
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    // 4 from L0 + the one L1 file inside their key span
    assert_eq!(info.input_files, 5);
    assert_eq!(store.level_counts(), vec![0, 2, 0, 0, 0, 0, 0]);
    assert_values(&store, &keys, &[3]);
    assert_eq!(
        store.get(&key(0x01, 9, 1, 1)).unwrap(),
        Some(b"nine".to_vec())
    );
    assert!(files_by_level(&store)[1].contains(&2));
}

#[test]
fn a_level_1_file_in_a_gap_between_the_sources_is_merged_too() {
    // the L0 files hold lap 1 or lap 3, none of them lap 2. the merged output covers laps 1-3,
    // so the L1 file holding lap 2 has to be an input, or L1 would overlap
    let dir: TempDir = TempDir::new().unwrap();
    let lap2: Vec<u8> = key(0x01, 1, 2, 1);
    let store: Store = open_planned(
        dir.path(),
        config(l0_only()),
        vec![(1, vec![(lap2.clone(), 1, put_op(b"lap 2"))])],
    );
    let lap1: Vec<u8> = key(0x01, 1, 1, 1);
    let lap3: Vec<u8> = key(0x01, 1, 3, 1);
    for (key, value) in [(&lap1, 0u8), (&lap1, 1), (&lap3, 0), (&lap3, 1)] {
        store.put(key.clone(), vec![value]).unwrap();
        flush(&store);
    }

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!(info.input_files, 5);
    assert_eq!(store.level_counts(), vec![0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(store.get(&lap1).unwrap(), Some(vec![1]));
    assert_eq!(store.get(&lap2).unwrap(), Some(b"lap 2".to_vec()));
    assert_eq!(store.get(&lap3).unwrap(), Some(vec![1]));
}

// ---- output files ----

#[test]
fn outputs_split_at_namespace_and_session() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    // every flush holds telemetry and position of sessions 1 and 2
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for namespace in [0x01, 0x02] {
        for session in [1, 2] {
            keys.extend(session_keys(namespace, session, 2));
        }
    }
    for i in 0..4u8 {
        put_all(&store, &keys, &[i]);
        flush(&store);
    }

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!(info.output_files, 4);
    for entries in entries_in_level(&store, 1) {
        let first: &[u8] = &entries[0].key[..5];
        assert!(entries.iter().all(|record| &record.key[..5] == first));
    }
    assert_values(&store, &keys, &[3]);
}

#[test]
fn outputs_split_at_the_target_file_size() {
    let dir: TempDir = TempDir::new().unwrap();
    let mut config: Config = config(l0_only());
    // 12-byte keys, 100-byte values: a new file every 3 entries
    config.sstable.target_file_bytes = 300;
    let store: Store = open(dir.path(), config.clone());
    let keys: Vec<Vec<u8>> = session_keys(0x01, 1, 4);
    for _ in 0..4 {
        put_all(&store, &keys, &[7; 100]);
        flush(&store);
    }

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!(info.output_files, 4);
    assert_values(&store, &keys, &[7; 100]);
    // the manifest checks that L1 doesn't overlap when it loads
    drop(store);
    let store: Store = open(dir.path(), config);
    assert_eq!(store.level_counts(), vec![0, 4, 0, 0, 0, 0, 0]);
}

// ---- tombstones ----

#[test]
fn a_tombstone_with_nothing_below_is_dropped() {
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = key(0x01, 1, 1, 1);
    let j: Vec<u8> = key(0x01, 1, 2, 1);
    let between: Vec<u8> = key(0x01, 1, 1, 2);
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![
            (
                1,
                vec![(k.clone(), 5, Op::Delete), (j.clone(), 6, put_op(b"j"))],
            ),
            // in the way in L2, so this is a merge, not a trivial move (a move keeps tombstones)
            (2, vec![(between.clone(), 1, put_op(b"between"))]),
        ],
    );

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert!(!info.trivial_move);
    assert_eq!(info.tombstones_dropped, 1);
    assert_eq!(store.get(&k).unwrap(), None);
    assert_eq!(store.get(&j).unwrap(), Some(b"j".to_vec()));
    let entries: Vec<Vec<Record>> = entries_in_level(&store, 2);
    let keys: Vec<Vec<u8>> = entries[0].iter().map(|record| record.key.clone()).collect();
    assert_eq!(keys, vec![between, j]);
}

#[test]
fn a_tombstone_is_kept_while_a_deeper_file_may_hold_its_key() {
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = key(0x01, 1, 1, 1);
    let j: Vec<u8> = key(0x01, 1, 2, 1);
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![
            (
                1,
                vec![(k.clone(), 5, Op::Delete), (j.clone(), 6, put_op(b"j"))],
            ),
            // in the way in L2, so this is a merge (a trivial move keeps tombstones anyway)
            (2, vec![(key(0x01, 1, 1, 2), 2, put_op(b"between"))]),
            (4, vec![(k.clone(), 1, put_op(b"old"))]),
        ],
    );

    // L1 is the most over its target (its target is the smallest)
    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!((info.from_level, info.to_level), (1, 2));
    assert!(!info.trivial_move);
    assert_eq!(info.tombstones_dropped, 0);
    // dropped here, the L4 value would come back
    assert_eq!(store.get(&k).unwrap(), None);
    assert_eq!(store.scan(&k, &key(0x01, 2, 0, 0)).unwrap().len(), 2);
}

#[test]
fn compacting_into_the_bottom_level_drops_the_tombstone_and_the_value_it_hid() {
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = key(0x01, 1, 1, 1);
    let j: Vec<u8> = key(0x01, 1, 2, 1);
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![
            (
                5,
                vec![(k.clone(), 5, Op::Delete), (j.clone(), 6, put_op(b"j"))],
            ),
            (6, vec![(k.clone(), 1, put_op(b"old"))]),
        ],
    );

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!((info.from_level, info.to_level), (5, 6));
    assert_eq!(info.tombstones_dropped, 1);
    assert_eq!(store.get(&k).unwrap(), None);
    let entries: Vec<Vec<Record>> = entries_in_level(&store, 6);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].len(), 1);
    assert_eq!(entries[0][0].key, j);
}

#[test]
fn a_tombstone_and_the_value_it_hid_can_both_go() {
    // the value is in L2, merged with the tombstone above it. nothing deeper: both go
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = key(0x01, 1, 1, 1);
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![
            (1, vec![(k.clone(), 5, Op::Delete)]),
            (2, vec![(k.clone(), 1, put_op(b"old"))]),
        ],
    );

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!(info.input_files, 2);
    assert_eq!(info.output_files, 0);
    assert_eq!(store.level_counts(), vec![0; LEVELS]);
    assert_eq!(store.get(&k).unwrap(), None);
    assert_eq!(sst_files_on_disk(dir.path()), 0);
}

// ---- size targets ----

#[test]
fn a_level_over_its_target_moves_a_file_down() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![(1, vec![(key(0x01, 1, 1, 1), 1, put_op(b"a"))])],
    );

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    assert_eq!((info.from_level, info.to_level), (1, 2));
    assert!(info.trivial_move);
    assert_eq!(files_by_level(&store)[2], vec![1]);
}

#[test]
fn files_in_a_level_take_turns() {
    // picked again and again from the same files: the cursor moves on each time and wraps
    // around, so a file with small keys can't be picked forever while the others wait
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_planned(
        dir.path(),
        config(sizes_only()),
        vec![
            (1, vec![(key(0x01, 1, 1, 1), 1, put_op(b"a"))]),
            (1, vec![(key(0x01, 2, 1, 1), 2, put_op(b"b"))]),
            (1, vec![(key(0x01, 3, 1, 1), 3, put_op(b"c"))]),
        ],
    );
    let state: MutexGuard<'_, State> = store.inner.state.lock().unwrap();
    let mut cursor: Cursor = Cursor::new();

    let picked: Vec<u64> = (0..4)
        .map(|_| {
            let plan: Plan = pick(&state, &sizes_only(), &mut cursor).unwrap();
            assert_eq!(plan.from_level, 1);
            plan.inputs[0].meta.file_number
        })
        .collect();

    assert_eq!(picked, vec![1, 2, 3, 1]);
}

#[test]
fn compact_now_leaves_every_level_within_its_target() {
    let dir: TempDir = TempDir::new().unwrap();
    let compaction: CompactionConfig = CompactionConfig {
        l0_trigger: 2,
        level1_bytes: 2_000,
        level_ratio: 2,
        ..CompactionConfig::default()
    };
    let mut config: Config = config(compaction.clone());
    config.sstable.target_file_bytes = 1_000;
    let store: Store = open(dir.path(), config.clone());
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for round in 0..12u32 {
        let session_keys: Vec<Vec<u8>> = session_keys(0x01, round % 5, 6);
        put_all(&store, &session_keys, &[round as u8; 60]);
        flush(&store);
        keys.extend(session_keys);
    }

    let done: Vec<CompactionInfo> = store.compact_now().unwrap();

    assert!(done.len() > 1);
    assert!(done.iter().any(|info| info.to_level >= 2));
    assert!(store.level_counts()[0] < 2);
    for level in 1..BOTTOM_LEVEL as usize {
        let bytes: u64 = manifest_of(&store)
            .sstables
            .iter()
            .filter(|sst| sst.level as usize == level)
            .map(|sst| sst.file_size)
            .sum();
        assert!(
            bytes <= level_target(&compaction, level),
            "L{level}: {bytes} bytes"
        );
    }
    // every key has its newest value: the last round that wrote its session
    for round in 0..12u32 {
        let session: u32 = round % 5;
        let last_round: u32 = (0..12).filter(|r| r % 5 == session).max().unwrap();
        assert_values(
            &store,
            &session_keys(0x01, session, 6),
            &[last_round as u8; 60],
        );
    }
    assert_eq!(store.compact_once().unwrap(), None);
    assert_eq!(sst_files_on_disk(dir.path()), store.sstable_count());

    drop(store);
    let store: Store = open(dir.path(), config);
    assert_values(&store, &session_keys(0x01, 4, 6), &[9; 60]);
}

#[test]
fn stats_count_compactions_and_their_bytes() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    four_overlapping_l0_files(&store);

    let info: CompactionInfo = store.compact_once().unwrap().unwrap();

    let stats: StoreStats = store.stats();
    assert_eq!(stats.compactions, 1);
    assert_eq!(stats.trivial_moves, 0);
    assert_eq!(stats.compaction_bytes_read, info.bytes_read);
    assert_eq!(stats.compaction_bytes_written, info.bytes_written);
}

// ---- rule 13 ----

#[test]
fn level_0_files_newer_than_a_waiting_memtable_stay_in_level_0() {
    // memtable A (older) fails to flush and waits for a retry, B (newer) flushes. moving B to
    // L1 now would put A, flushed later into L0, above newer data: a get would return A's value
    let dir: TempDir = TempDir::new().unwrap();
    let compaction: CompactionConfig = CompactionConfig {
        l0_trigger: 1,
        ..l0_only()
    };
    let store: Store = open(dir.path(), config(compaction));
    let k: Vec<u8> = key(0x01, 1, 1, 1);
    store.put(k.clone(), b"older".to_vec()).unwrap();
    {
        let mut wal: MutexGuard<'_, WalState> = store.inner.wal.lock().unwrap();
        store.inner.swap(&mut wal).unwrap();
    }
    store.put(k.clone(), b"newer".to_vec()).unwrap();
    {
        let mut wal: MutexGuard<'_, WalState> = store.inner.wal.lock().unwrap();
        store.inner.swap(&mut wal).unwrap();
    }
    // B flushes first, A still waits
    let b: Arc<Frozen> = store.inner.state.lock().unwrap().frozen[1].frozen.clone();
    assert!(store.inner.run_flush(&b, FlushStep::Install).is_ok());

    assert_eq!(store.compact_once().unwrap(), None);
    assert_eq!(store.level_counts()[0], 1);

    let a: Arc<Frozen> = store.inner.state.lock().unwrap().frozen[0].frozen.clone();
    assert!(store.inner.run_flush(&a, FlushStep::Install).is_ok());
    store.compact_now().unwrap();

    assert_eq!(store.level_counts()[0], 0);
    assert_eq!(store.get(&k).unwrap(), Some(b"newer".to_vec()));
}

// ---- crashes and failures ----

#[test]
fn a_crash_before_the_manifest_save_changes_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);

    store.compact_once_until(CompactStep::WriteOutputs).unwrap();
    // the outputs exist but nothing lists them, reads still use the inputs
    assert_eq!(sst_files_on_disk(dir.path()), 5);
    assert_values(&store, &keys, &[3]);
    drop(store);

    let store: Store = open(dir.path(), config(l0_only()));
    assert_eq!(store.level_counts(), vec![4, 0, 0, 0, 0, 0, 0]);
    assert_eq!(sst_files_on_disk(dir.path()), 4);
    assert_values(&store, &keys, &[3]);
}

#[test]
fn a_crash_after_the_manifest_save_keeps_the_compaction() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);

    store.compact_once_until(CompactStep::SaveManifest).unwrap();
    drop(store);

    let store: Store = open(dir.path(), config(l0_only()));
    assert_eq!(store.level_counts(), vec![0, 1, 0, 0, 0, 0, 0]);
    // the inputs aren't listed anymore, open deleted them
    assert_eq!(sst_files_on_disk(dir.path()), 1);
    assert_values(&store, &keys, &[3]);
}

#[test]
fn a_crash_before_the_inputs_are_deleted_loses_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);

    store.compact_once_until(CompactStep::Install).unwrap();
    assert_eq!(store.level_counts(), vec![0, 1, 0, 0, 0, 0, 0]);
    assert_eq!(sst_files_on_disk(dir.path()), 5);
    drop(store);

    let store: Store = open(dir.path(), config(l0_only()));
    assert_eq!(sst_files_on_disk(dir.path()), 1);
    assert_values(&store, &keys, &[3]);
}

#[test]
fn a_failed_compaction_leaves_the_store_as_it_was() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    let listed: Vec<SstMeta> = manifest_of(&store).sstables;
    store
        .inner
        .hooks
        .fail_compactions
        .store(1, Ordering::SeqCst);

    assert!(matches!(store.compact_once(), Err(StoreError::Io(_))));

    // only next_file_number moved on: numbers handed out are never reused
    assert_eq!(manifest_of(&store).sstables, listed);
    assert_eq!(sst_files_on_disk(dir.path()), 4);
    assert_values(&store, &keys, &[3]);
    // not failed: writes and the next compaction work
    store.put(key(0x01, 7, 1, 1), b"x".to_vec()).unwrap();
    assert!(store.compact_once().unwrap().is_some());
    assert_values(&store, &keys, &[3]);
}

#[test]
fn a_failed_store_refuses_to_compact() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    four_overlapping_l0_files(&store);
    store.inner.mark_failed();

    assert!(matches!(store.compact_once(), Err(StoreError::Failed)));
}

#[test]
fn levels_after_compaction_survive_reopen() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    store.compact_now().unwrap();
    let levels: Vec<usize> = store.level_counts();
    drop(store);

    let store: Store = open(dir.path(), config(l0_only()));

    assert_eq!(store.level_counts(), levels);
    assert_values(&store, &keys, &[3]);
    assert!(dir.path().join(MANIFEST_FILE_NAME).exists());
}

// ---- with delete session and bulk load ----

#[test]
fn a_session_can_still_be_dropped_after_compaction() {
    // flushes mix sessions in one file, compaction splits them again: drop_ranges refuses a
    // file that sticks out of the ranges, so this only works because of the split
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let one: Vec<Vec<u8>> = session_keys(0x01, 1, 2);
    let two: Vec<Vec<u8>> = session_keys(0x01, 2, 2);
    for i in 0..4u8 {
        put_all(&store, &one, &[i]);
        put_all(&store, &two, &[i]);
        flush(&store);
    }
    store.compact_now().unwrap();

    let info = store.drop_ranges(&[session_range(0x01, 1)]).unwrap();

    assert_eq!(info.files, 1);
    assert_missing(&store, &one);
    assert_values(&store, &two, &[3]);
}

#[test]
fn ingest_lands_beside_compacted_files() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path(), config(l0_only()));
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    store.compact_now().unwrap();

    let mut ingest = store.begin_ingest().unwrap();
    let other: Vec<Vec<u8>> = session_keys(0x01, 5, 2);
    for key in &other {
        ingest.put(key.clone(), b"ingested".to_vec()).unwrap();
    }
    ingest.commit().unwrap();

    assert_eq!(store.level_counts(), vec![0, 1, 0, 0, 0, 0, 1]);
    assert_values(&store, &keys, &[3]);
    assert_values(&store, &other, b"ingested");
}

#[test]
fn a_drop_during_a_compaction_wins_and_the_compaction_picks_again() {
    // the compaction writes its outputs with no lock held. a drop of one of its inputs in that
    // window must not be undone by the swap listing the outputs
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(open(dir.path(), config(l0_only())));
    let one: Vec<Vec<u8>> = session_keys(0x01, 1, 2);
    let two: Vec<Vec<u8>> = session_keys(0x01, 2, 2);
    for (keys, value) in [(&one, 0u8), (&one, 1), (&two, 0), (&two, 1)] {
        put_all(&store, keys, &[value]);
        flush(&store);
    }
    store
        .inner
        .hooks
        .pause_compaction
        .store(true, Ordering::SeqCst);

    let compacting: Arc<Store> = store.clone();
    let handle = thread::spawn(move || compacting.compact_once());
    let started: Instant = Instant::now();
    while !store.inner.hooks.compaction_paused.load(Ordering::SeqCst) {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "compaction never paused"
        );
        thread::sleep(Duration::from_millis(1));
    }
    let dropped = store.drop_ranges(&[session_range(0x01, 1)]).unwrap();
    store
        .inner
        .hooks
        .pause_compaction
        .store(false, Ordering::SeqCst);
    let result: Option<CompactionInfo> = handle.join().unwrap().unwrap();

    assert_eq!(dropped.files, 2);
    // 2 files left in L0, under the trigger: nothing to compact after the retry
    assert_eq!(result, None);
    assert_missing(&store, &one);
    assert_values(&store, &two, &[1]);
    assert_eq!(sst_files_on_disk(dir.path()), store.sstable_count());
}

// ---- the compaction thread (4d) ----

// no flush thread, flush() still makes one L0 file per call, plus a real compaction thread
// that wakes on every flush. close stops it like any store
fn open_with_compaction_thread(dir: &Path, config: Config) -> Store {
    let store: Store = open(dir, config);
    let inner: Arc<Inner> = store.inner.clone();
    let handle = thread::Builder::new()
        .name("lsm-compaction".to_string())
        .spawn(move || inner.compaction_loop())
        .unwrap();
    *store.compaction_thread.lock().unwrap() = Some(handle);
    store
}

// polls until done() or fails after 10 s. only a hang decides the outcome
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let started: Instant = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(10), "{what}");
        thread::sleep(Duration::from_millis(1));
    }
}

fn wait_until_paused(store: &Store) {
    wait_until("compaction never paused", || {
        store.inner.hooks.compaction_paused.load(Ordering::SeqCst)
    });
}

fn set_paused(store: &Store, paused: bool) {
    store
        .inner
        .hooks
        .pause_compaction
        .store(paused, Ordering::SeqCst);
}

// retries right away, so the tests don't wait out a backoff
fn fast_retries() -> CompactionConfig {
    CompactionConfig {
        retry_backoff_ms: 1,
        ..l0_only()
    }
}

#[test]
fn the_thread_compacts_once_level_0_is_full() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_compaction_thread(dir.path(), config(l0_only()));

    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    // counted after the levels changed, so they're done by then
    wait_until("level 0 never compacted", || store.stats().compactions == 1);

    assert_eq!(store.level_counts()[0], 0);
    assert_eq!(store.level_counts()[1], 1);
    assert_values(&store, &keys, &[3]);
    // the inputs are deleted right after the swap the counts above saw
    wait_until("inputs never deleted", || {
        sst_files_on_disk(dir.path()) == store.sstable_count()
    });
}

#[test]
fn open_starts_the_thread_and_it_compacts_what_was_left() {
    // a store closed with a full L0 compacts right after the next open
    let dir: TempDir = TempDir::new().unwrap();
    let keys: Vec<Vec<u8>> = {
        let store: Store = open(dir.path(), config(l0_only()));
        four_overlapping_l0_files(&store)
    };

    let store: Store = Store::open(dir.path(), config(l0_only())).unwrap();
    wait_until("level 0 never compacted", || store.level_counts()[0] == 0);

    assert_values(&store, &keys, &[3]);
    store.close().unwrap();
}

#[test]
fn with_auto_off_only_compact_once_compacts() {
    let dir: TempDir = TempDir::new().unwrap();
    let compaction: CompactionConfig = CompactionConfig {
        auto: false,
        ..l0_only()
    };
    let keys: Vec<Vec<u8>> = {
        let store: Store = open(dir.path(), config(compaction.clone()));
        four_overlapping_l0_files(&store)
    };

    // a real open: flush thread yes, compaction thread no
    let store: Store = Store::open(dir.path(), config(compaction)).unwrap();
    assert!(store.compaction_thread.lock().unwrap().is_none());
    assert_eq!(store.level_counts()[0], 4);

    assert!(store.compact_once().unwrap().is_some());
    assert_eq!(store.level_counts()[0], 0);
    assert_values(&store, &keys, &[3]);
}

#[test]
fn a_failed_background_compaction_is_tried_again() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_compaction_thread(dir.path(), config(fast_retries()));
    store
        .inner
        .hooks
        .fail_compactions
        .store(1, Ordering::SeqCst);

    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    wait_until("never compacted", || store.stats().compactions == 1);

    let stats: StoreStats = store.stats();
    assert_eq!(stats.failed_compaction_attempts, 1);
    assert!(!store.inner.state.lock().unwrap().failed);
    assert_values(&store, &keys, &[3]);
    // the failed try left nothing behind, and the good one deletes its inputs right after the
    // swap the count above saw
    wait_until("files left behind", || {
        sst_files_on_disk(dir.path()) == store.sstable_count()
    });
}

#[test]
fn after_max_attempts_the_thread_waits_for_the_next_flush() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_compaction_thread(dir.path(), config(fast_retries()));
    store
        .inner
        .hooks
        .fail_compactions
        .store(1_000, Ordering::SeqCst);

    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    wait_until("never failed 3 times", || {
        store.stats().failed_compaction_attempts == 3
    });
    // paused: no 4th try however long it waits. this can only pass wrongly, never fail wrongly
    thread::sleep(Duration::from_millis(100));
    assert_eq!(store.stats().failed_compaction_attempts, 3);
    assert_eq!(store.level_counts()[0], 4);
    // writes and reads kept working the whole time
    assert_values(&store, &keys, &[3]);

    // the disk is fine again, the next flush resumes it
    store
        .inner
        .hooks
        .fail_compactions
        .store(0, Ordering::SeqCst);
    put_all(&store, &keys, &[4]);
    flush(&store);
    wait_until("never resumed", || store.stats().compactions == 1);

    assert_eq!(store.level_counts()[0], 0);
    assert_values(&store, &keys, &[4]);
}

#[test]
fn close_lets_the_running_compaction_finish() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(open_with_compaction_thread(dir.path(), config(l0_only())));
    set_paused(&store, true);
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    wait_until_paused(&store);

    let closing: Arc<Store> = store.clone();
    let close = thread::spawn(move || closing.close());
    thread::sleep(Duration::from_millis(50));
    assert!(!close.is_finished(), "close didn't wait for the compaction");
    set_paused(&store, false);
    close.join().unwrap().unwrap();
    drop(store);

    let store: Store = open(dir.path(), config(l0_only()));
    assert_eq!(store.level_counts()[0], 0);
    assert_values(&store, &keys, &[3]);
    assert_eq!(sst_files_on_disk(dir.path()), store.sstable_count());
}

#[test]
fn close_stops_an_idle_thread() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(open_with_compaction_thread(dir.path(), config(l0_only())));

    let closing: Arc<Store> = store.clone();
    let close = thread::spawn(move || closing.close());
    wait_until("close hung on the compaction thread", || {
        close.is_finished()
    });
    close.join().unwrap().unwrap();
}

#[test]
fn puts_and_flushes_never_wait_for_the_compaction_thread() {
    // rule 12: a compaction stuck mid-way holds no lock a put or a flush needs
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(open_with_compaction_thread(dir.path(), config(l0_only())));
    set_paused(&store, true);
    let keys: Vec<Vec<u8>> = four_overlapping_l0_files(&store);
    wait_until_paused(&store);

    let writing: Arc<Store> = store.clone();
    let writes_keys: Vec<Vec<u8>> = keys.clone();
    let writes = thread::spawn(move || {
        for value in 10..13u8 {
            put_all(&writing, &writes_keys, &[value]);
            flush(&writing);
        }
    });
    wait_until("puts and flushes waited for the compaction", || {
        writes.is_finished()
    });
    writes.join().unwrap();
    assert_values(&store, &keys, &[12]);

    set_paused(&store, false);
    wait_until("never compacted", || store.stats().compactions >= 1);
    store.close().unwrap();
    assert_values(&store, &keys, &[12]);
}
