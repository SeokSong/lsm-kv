// written by Claude from md-notes/delete-session-decisions.md: the code in drop_range.rs has to
// pass these. every session is bulk loaded, so each one sits in files of its own (the 5 byte
// split: namespace + session)
use super::*;
use crate::config::{Config, MemtableConfig, SstableConfig};
use crate::store::{DropError, Ingest, Store, StoreError};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use tempfile::TempDir;

// 12 byte key: namespace | session (4) | car (2) | lap (2) | sector | chunk (2)
fn key(namespace: u8, session: u32, car: u16, lap: u16, sector: u8) -> Vec<u8> {
    let mut key: Vec<u8> = vec![namespace];
    key.extend_from_slice(&session.to_be_bytes());
    key.extend_from_slice(&car.to_be_bytes());
    key.extend_from_slice(&lap.to_be_bytes());
    key.push(sector);
    key.extend_from_slice(&0u16.to_be_bytes());
    key
}

// one session's keys in one namespace, in key order: 2 cars x 3 laps x 3 sectors
fn keys_of(namespace: u8, session: u32) -> Vec<Vec<u8>> {
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for car in 1..=2 {
        for lap in 1..=3 {
            for sector in 1..=3 {
                keys.push(key(namespace, session, car, lap, sector));
            }
        }
    }
    keys
}

// [namespace | session, namespace | session + 1): every key of the session in that namespace
fn range_of(namespace: u8, session: u32) -> (Vec<u8>, Vec<u8>) {
    let mut start: Vec<u8> = vec![namespace];
    start.extend_from_slice(&session.to_be_bytes());
    let mut end: Vec<u8> = vec![namespace];
    end.extend_from_slice(&(session + 1).to_be_bytes());
    (start, end)
}

fn value_for(key: &[u8]) -> Vec<u8> {
    let mut value: Vec<u8> = key.to_vec();
    value.extend_from_slice(&[7; 40]);
    value
}

fn ingest(store: &Store, keys: &[Vec<u8>]) {
    let mut ingest: Ingest<'_> = store.begin_ingest().unwrap();
    for key in keys {
        ingest.put(key.clone(), value_for(key)).unwrap();
    }
    ingest.commit().unwrap();
}

// sessions 1, 2, 3 in namespaces 0x05 and 0x06, each import one bulk load (like racedata)
fn three_sessions(store: &Store) {
    for session in 1..=3 {
        let mut keys: Vec<Vec<u8>> = keys_of(0x05, session);
        keys.extend(keys_of(0x06, session));
        ingest(store, &keys);
    }
}

fn session(session: u32) -> Vec<Vec<u8>> {
    let mut keys: Vec<Vec<u8>> = keys_of(0x05, session);
    keys.extend(keys_of(0x06, session));
    keys
}

fn session_ranges(session: u32) -> Vec<(Vec<u8>, Vec<u8>)> {
    vec![range_of(0x05, session), range_of(0x06, session)]
}

fn assert_readable(store: &Store, keys: &[Vec<u8>]) {
    for key in keys {
        assert_eq!(store.get(key).unwrap(), Some(value_for(key)), "key {key:?}");
    }
}

fn assert_missing(store: &Store, keys: &[Vec<u8>]) {
    for key in keys {
        assert_eq!(store.get(key).unwrap(), None, "key {key:?}");
    }
}

fn sst_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .filter(|entry| {
            let name: String = entry.as_ref().unwrap().file_name().to_string_lossy().into();
            name.ends_with(".sst") || name.ends_with(".tmp")
        })
        .count()
}

fn manifest_of(store: &Store) -> Manifest {
    store.inner.manifest.lock().unwrap().clone()
}

fn open(dir: &Path) -> Store {
    Store::open(dir, Config::default()).unwrap()
}

// every key in the store, by scan
fn all_keys(store: &Store) -> Vec<Vec<u8>> {
    store
        .scan(&[0x00], &[0xFF])
        .unwrap()
        .into_iter()
        .map(|kv| kv.key)
        .collect()
}

// ---------- dropping ----------

#[test]
fn drops_one_session_and_keeps_the_others() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let files_before: usize = sst_files(dir.path());

    let info: DropInfo = store.drop_ranges(&session_ranges(2)).unwrap();

    // one file per namespace of the session
    assert_eq!(info.files, 2);
    assert!(info.bytes > 0);
    assert_missing(&store, &session(2));
    assert_readable(&store, &session(1));
    assert_readable(&store, &session(3));
    assert_eq!(store.sstable_count(), 4);
    assert_eq!(manifest_of(&store).sstables.len(), 4);
    // the files are gone from the disk: the space is free
    assert_eq!(sst_files(dir.path()), files_before - 2);
}

#[test]
fn bytes_are_the_dropped_files_sizes() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let expected: u64 = manifest_of(&store)
        .sstables
        .iter()
        .filter(|meta| meta.first_key[1..5] == 2u32.to_be_bytes())
        .map(|meta| meta.file_size)
        .sum();
    assert_eq!(
        store.drop_ranges(&session_ranges(2)).unwrap().bytes,
        expected
    );
}

#[test]
fn a_scan_no_longer_sees_the_session() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.drop_ranges(&session_ranges(2)).unwrap();
    let mut expected: Vec<Vec<u8>> = keys_of(0x05, 1);
    expected.extend(keys_of(0x05, 3));
    expected.extend(keys_of(0x06, 1));
    expected.extend(keys_of(0x06, 3));
    assert_eq!(all_keys(&store), expected);
}

#[test]
fn several_ranges_go_in_one_call() {
    // a whole session across its namespaces, and a second session too
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let mut ranges: Vec<(Vec<u8>, Vec<u8>)> = session_ranges(1);
    ranges.extend(session_ranges(3));
    assert_eq!(store.drop_ranges(&ranges).unwrap().files, 4);
    assert_missing(&store, &session(1));
    assert_missing(&store, &session(3));
    assert_readable(&store, &session(2));
}

#[test]
fn a_session_split_over_several_files_goes_whole() {
    // small target file size: one session's namespace is several files
    let dir: TempDir = TempDir::new().unwrap();
    let config: Config = Config {
        sstable: SstableConfig {
            target_file_bytes: 300,
            ..SstableConfig::default()
        },
        ..Config::default()
    };
    let store: Store = Store::open(dir.path(), config).unwrap();
    three_sessions(&store);
    let info: DropInfo = store.drop_ranges(&session_ranges(2)).unwrap();
    assert!(info.files > 2, "{info:?}");
    assert_missing(&store, &session(2));
    assert_readable(&store, &session(1));
    assert_readable(&store, &session(3));
}

#[test]
fn nothing_in_the_ranges_drops_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let before: Manifest = manifest_of(&store);
    let info: DropInfo = store.drop_ranges(&session_ranges(9)).unwrap();
    assert_eq!(info, DropInfo { files: 0, bytes: 0 });
    assert_eq!(manifest_of(&store), before);
    assert_eq!(store.drop_ranges(&[]).unwrap().files, 0);
}

#[test]
fn an_empty_store_drops_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    assert_eq!(store.drop_ranges(&session_ranges(1)).unwrap().files, 0);
}

#[test]
fn a_range_touching_a_file_end_exactly_keeps_it() {
    // end is exclusive: [0x05 | 2, 0x05 | 3) never touches session 3's first key 0x05 | 3 ...
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.drop_ranges(&[range_of(0x05, 2)]).unwrap();
    assert_readable(&store, &keys_of(0x05, 3));
    assert_readable(&store, &keys_of(0x05, 1));
    assert_missing(&store, &keys_of(0x05, 2));
    // the other namespace of session 2 wasn't asked for
    assert_readable(&store, &keys_of(0x06, 2));
}

// ---------- refusals: nothing changes ----------

#[test]
fn a_file_sticking_out_of_the_ranges_is_refused() {
    // no split: one file holds every session, so session 2's range cuts through it
    let dir: TempDir = TempDir::new().unwrap();
    let config: Config = Config {
        sstable: SstableConfig {
            split_prefix_len: 0,
            ..SstableConfig::default()
        },
        ..Config::default()
    };
    let store: Store = Store::open(dir.path(), config).unwrap();
    let mut keys: Vec<Vec<u8>> = Vec::new();
    for session in 1..=3 {
        keys.extend(keys_of(0x05, session));
    }
    ingest(&store, &keys);
    let before: Manifest = manifest_of(&store);
    let files: usize = sst_files(dir.path());

    let result = store.drop_ranges(&[range_of(0x05, 2)]);
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Straddles))),
        "{result:?}"
    );
    assert_readable(&store, &keys);
    assert_eq!(manifest_of(&store), before);
    assert_eq!(sst_files(dir.path()), files);
}

#[test]
fn a_range_covering_part_of_a_file_is_refused() {
    // only lap 1 of session 2: the session's file sticks out
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let half: (Vec<u8>, Vec<u8>) = (key(0x05, 2, 1, 1, 0), key(0x05, 2, 1, 2, 0));
    let result = store.drop_ranges(&[half]);
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Straddles))),
        "{result:?}"
    );
    assert_readable(&store, &session(2));
}

#[test]
fn one_bad_range_refuses_the_whole_call() {
    // session 1 could go, but the second range cuts a file: nothing is dropped
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let mut ranges: Vec<(Vec<u8>, Vec<u8>)> = session_ranges(1);
    ranges.push((key(0x05, 2, 1, 1, 0), key(0x05, 2, 1, 2, 0)));
    assert!(store.drop_ranges(&ranges).is_err());
    assert_readable(&store, &session(1));
    assert_readable(&store, &session(2));
    assert_eq!(store.sstable_count(), 6);
}

#[test]
fn a_put_in_the_ranges_still_in_the_memtable_is_refused() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.put(key(0x07, 2, 0, 0, 0), vec![1]).unwrap();
    let mut ranges: Vec<(Vec<u8>, Vec<u8>)> = session_ranges(2);
    ranges.push(range_of(0x07, 2));
    let result = store.drop_ranges(&ranges);
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Unflushed))),
        "{result:?}"
    );
    assert_readable(&store, &session(2));
}

#[test]
fn a_delete_in_the_ranges_still_in_the_memtable_is_refused() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.delete(key(0x05, 2, 1, 1, 1)).unwrap();
    let result = store.drop_ranges(&session_ranges(2));
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Unflushed))),
        "{result:?}"
    );
}

#[test]
fn a_put_in_a_frozen_memtable_is_refused() {
    // the flush thread is paused: the swapped out memtable waits in the frozen queue
    let dir: TempDir = TempDir::new().unwrap();
    let config: Config = Config {
        memtable: MemtableConfig {
            flush_threshold_bytes: 200,
            max_frozen: 4,
        },
        ..Config::default()
    };
    let store: Store = Store::open(dir.path(), config).unwrap();
    three_sessions(&store);
    store.inner.hooks.pause_flush.store(true, Ordering::SeqCst);
    store.put(key(0x05, 2, 9, 9, 1), vec![1; 150]).unwrap();
    // the next put swaps the first one out
    store.put(key(0x09, 1, 0, 0, 0), vec![1; 150]).unwrap();
    assert!(!store.inner.state.lock().unwrap().frozen.is_empty());

    // unpause even if drop_ranges panics, or closing the store waits for the flush forever
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.drop_ranges(&session_ranges(2))
    }));
    store.inner.hooks.pause_flush.store(false, Ordering::SeqCst);
    let result = result.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Unflushed))),
        "{result:?}"
    );
}

#[test]
fn a_put_outside_the_ranges_doesnt_matter() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.put(key(0x05, 3, 9, 9, 9), vec![1]).unwrap();
    store.drop_ranges(&session_ranges(2)).unwrap();
    assert_missing(&store, &session(2));
    assert_eq!(store.get(&key(0x05, 3, 9, 9, 9)).unwrap(), Some(vec![1]));
}

#[test]
fn a_range_that_ends_before_it_starts_is_refused() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let (start, end) = range_of(0x05, 2);
    for bad in [(end.clone(), start.clone()), (start.clone(), start.clone())] {
        let result = store.drop_ranges(&[bad]);
        assert!(
            matches!(result, Err(StoreError::Drop(DropError::EmptyRange))),
            "{result:?}"
        );
    }
    assert_readable(&store, &session(2));
}

#[test]
fn a_closed_or_failed_store_refuses() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.inner.mark_failed();
    assert!(matches!(
        store.drop_ranges(&session_ranges(2)),
        Err(StoreError::Failed)
    ));

    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.close().unwrap();
    assert!(matches!(
        store.drop_ranges(&session_ranges(2)),
        Err(StoreError::Closed)
    ));
    assert_readable(&store, &session(2));
}

// ---------- after a drop ----------

#[test]
fn a_drop_survives_a_reopen() {
    let dir: TempDir = TempDir::new().unwrap();
    {
        let store: Store = open(dir.path());
        three_sessions(&store);
        store.drop_ranges(&session_ranges(2)).unwrap();
    }
    let store: Store = open(dir.path());
    assert_missing(&store, &session(2));
    assert_readable(&store, &session(1));
    assert_readable(&store, &session(3));
    assert_eq!(store.sstable_count(), 4);
}

#[test]
fn the_session_can_be_imported_again() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.drop_ranges(&session_ranges(2)).unwrap();
    ingest(&store, &session(2));
    assert_readable(&store, &session(2));
    assert_eq!(store.sstable_count(), 6);
}

#[test]
fn writes_keep_working_after_a_drop() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store.drop_ranges(&session_ranges(2)).unwrap();
    store.put(key(0x09, 1, 0, 0, 0), vec![3]).unwrap();
    assert_eq!(store.get(&key(0x09, 1, 0, 0, 0)).unwrap(), Some(vec![3]));
}

// ---------- crashes: drop the store part way (no close), reopen ----------

fn crash_during_drop(dir: &Path, stop_after: DropStep) -> Store {
    {
        let store: Store = open(dir);
        three_sessions(&store);
        store
            .drop_ranges_until(&session_ranges(2), stop_after)
            .unwrap();
        // the "crash": no more steps run
    }
    open(dir)
}

#[test]
fn crash_after_the_manifest_is_saved() {
    // the files are still on disk, unlisted: the reopen deletes them
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = crash_during_drop(dir.path(), DropStep::SaveManifest);
    assert_missing(&store, &session(2));
    assert_readable(&store, &session(1));
    assert_readable(&store, &session(3));
    assert_eq!(sst_files(dir.path()), 4);
}

#[test]
fn crash_before_the_files_are_deleted() {
    let dir: TempDir = TempDir::new().unwrap();
    {
        let store: Store = open(dir.path());
        three_sessions(&store);
        store
            .drop_ranges_until(&session_ranges(2), DropStep::Install)
            .unwrap();
        // gone for reads already, still on disk
        assert_missing(&store, &session(2));
        assert_eq!(sst_files(dir.path()), 6);
    }
    let store: Store = open(dir.path());
    assert_missing(&store, &session(2));
    assert_eq!(sst_files(dir.path()), 4);
}

#[test]
fn after_save_reads_still_work_until_install() {
    // the manifest no longer lists them, but the live list does until the install step
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    store
        .drop_ranges_until(&session_ranges(2), DropStep::SaveManifest)
        .unwrap();
    assert_eq!(manifest_of(&store).sstables.len(), 4);
    assert_readable(&store, &session(2));
}

// ---------- the end is exclusive, exactly ----------

#[test]
fn a_file_starting_exactly_at_the_end_is_outside() {
    // the range ends at session 3's first key: session 3's file isn't touched
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let end: Vec<u8> = keys_of(0x05, 3)[0].clone();
    let info: DropInfo = store.drop_ranges(&[(range_of(0x05, 2).0, end)]).unwrap();
    assert_eq!(info.files, 1);
    assert_missing(&store, &keys_of(0x05, 2));
    assert_readable(&store, &keys_of(0x05, 3));
}

#[test]
fn a_file_whose_last_key_is_the_end_sticks_out() {
    // the range ends at session 2's last key: that key isn't in the range, so the file sticks out
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let last: Vec<u8> = keys_of(0x05, 2).last().unwrap().clone();
    let result = store.drop_ranges(&[(range_of(0x05, 2).0, last)]);
    assert!(
        matches!(result, Err(StoreError::Drop(DropError::Straddles))),
        "{result:?}"
    );
    assert_readable(&store, &session(2));
}

#[test]
fn a_range_starting_exactly_at_a_files_first_key_takes_it() {
    // start is inclusive
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open(dir.path());
    three_sessions(&store);
    let first: Vec<u8> = keys_of(0x05, 2)[0].clone();
    let info: DropInfo = store.drop_ranges(&[(first, range_of(0x05, 2).1)]).unwrap();
    assert_eq!(info.files, 1);
    assert_missing(&store, &keys_of(0x05, 2));
}
