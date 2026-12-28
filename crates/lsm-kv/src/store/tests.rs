use super::*;
use crate::config::{CompactionConfig, FlushConfig, MemtableConfig};
use crate::manifest::{LEVELS, MANIFEST_FILE_NAME};
use crate::merge::MergeError;
use crate::wal::{CorruptionReason, SizeField, WalError, encode};
use std::io::Write;
use std::sync::mpsc;
use tempfile::TempDir;

// 12-byte telemetry key from the design: namespace | session | car | lap | sector | seq
fn telemetry_key(lap: u16, sector: u8, seq: u16) -> Vec<u8> {
    let mut key: Vec<u8> = vec![0x01, 0x00, 0x2C, 0xFD, 0xDC, 0x00, 0x05];
    key.extend_from_slice(&lap.to_be_bytes());
    key.push(sector);
    key.extend_from_slice(&seq.to_be_bytes());
    key
}

// i-th key in key order: lap 1 sector 1, lap 1 sector 2, ...
fn nth_key(i: usize) -> Vec<u8> {
    telemetry_key((i / 3) as u16 + 1, (i % 3) as u8 + 1, 1)
}

// tiny flush threshold so a few puts make SSTables, 1 ms retry wait so retry tests are fast
fn small_config(flush_threshold_bytes: usize) -> Config {
    Config {
        memtable: MemtableConfig {
            flush_threshold_bytes,
            max_frozen: 1,
        },
        flush: FlushConfig {
            max_attempts: 3,
            retry_backoff_ms: 1,
        },
        // these tests count the files flushes make: no compaction thread moving them
        compaction: CompactionConfig {
            auto: false,
            ..CompactionConfig::default()
        },
        ..Config::default()
    }
}

// every file name in the store directory, sorted
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn wal_count(dir: &Path) -> usize {
    files_in(dir)
        .iter()
        .filter(|name| name.ends_with(".wal"))
        .count()
}

fn sst_count(dir: &Path) -> usize {
    files_in(dir)
        .iter()
        .filter(|name| name.ends_with(".sst"))
        .count()
}

// 12-byte key + 100-byte value = 112 bytes each
fn put_keys(store: &Store, keys: std::ops::Range<usize>) {
    for i in keys {
        store.put(nth_key(i), vec![i as u8; 100]).unwrap();
    }
}

fn assert_keys(store: &Store, keys: std::ops::Range<usize>) {
    for i in keys {
        assert_eq!(
            store.get(&nth_key(i)).unwrap(),
            Some(vec![i as u8; 100]),
            "key {i}"
        );
    }
}

// runs f on its own thread and fails the test if it takes longer than the timeout,
// so a deadlock fails the test instead of freezing CI
fn within<T: Send + 'static>(seconds: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(f());
    });
    receiver
        .recv_timeout(Duration::from_secs(seconds))
        .expect("timed out, deadlock?")
}

// test-only access to the store's insides
impl Store {
    // no flush thread: tests run the flush steps by hand
    fn open_without_flush_thread(dir: &Path, config: Config) -> Store {
        Store::open_with(dir, config, false).unwrap()
    }

    fn swap_memtable(&self) {
        let mut wal: MutexGuard<'_, WalState> = self.inner.wal.lock().unwrap();
        self.inner.swap(&mut wal).unwrap();
    }

    fn flush_oldest_until(&self, step: FlushStep) {
        let frozen: Arc<Frozen> = self.inner.state.lock().unwrap().frozen[0].frozen.clone();
        if self.inner.run_flush(&frozen, step).is_err() {
            panic!("flush failed");
        }
    }

    // until the frozen queue is empty or the store failed
    fn wait_for_flushes(&self) {
        let mut state: MutexGuard<'_, State> = self.inner.state.lock().unwrap();
        while !state.frozen.is_empty() && !state.failed {
            state = self
                .inner
                .state_changed
                .wait_timeout(state, Duration::from_millis(10))
                .unwrap()
                .0;
        }
    }

    fn frozen_count(&self) -> usize {
        self.inner.state.lock().unwrap().frozen.len()
    }

    fn active_len(&self) -> usize {
        self.inner.state.lock().unwrap().active.len()
    }

    fn active_size(&self) -> usize {
        self.inner.state.lock().unwrap().active.approximate_size()
    }

    fn is_failed(&self) -> bool {
        self.inner.state.lock().unwrap().failed
    }

    fn manifest(&self) -> Manifest {
        self.inner.manifest.lock().unwrap().clone()
    }

    fn active_segment(&self) -> u64 {
        self.inner.wal.lock().unwrap().segment
    }

    // entries per SSTable, in the order a get searches them (see sst_paths)
    fn sst_entry_counts(&self) -> Vec<usize> {
        let state: MutexGuard<'_, State> = self.inner.state.lock().unwrap();
        state
            .levels
            .iter()
            .flatten()
            .map(|sst| sst.reader.iter().count())
            .collect()
    }

    fn pause_flush(&self, paused: bool) {
        self.inner.hooks.pause_flush.store(paused, Ordering::SeqCst);
    }

    fn fail_next_flushes(&self, count: u32) {
        self.inner.hooks.fail_flushes.store(count, Ordering::SeqCst);
    }

    // file path of every SSTable, in the order a get searches them: L0 newest max_seq first,
    // then L1, L2, ... each in key order
    fn sst_paths(&self) -> Vec<PathBuf> {
        let state: MutexGuard<'_, State> = self.inner.state.lock().unwrap();
        state
            .levels
            .iter()
            .flatten()
            .map(|sst| sst.reader.path().to_path_buf())
            .collect()
    }

    // every memtable waiting out a retry becomes due now, so a test decides when a retry
    // happens instead of racing the backoff timer
    fn retry_now(&self) {
        let mut state: MutexGuard<'_, State> = self.inner.state.lock().unwrap();
        for slot in state.frozen.iter_mut() {
            slot.retry_at = None;
        }
        self.inner.state_changed.notify_all();
    }
}

#[test]
fn open_creates_directory_manifest_and_segment() {
    let dir: TempDir = TempDir::new().unwrap();
    let store_dir: PathBuf = dir.path().join("data").join("lsm");

    let store: Store = Store::open(&store_dir, Config::default()).unwrap();

    assert_eq!(store.dir(), store_dir.as_path());
    assert_eq!(files_in(&store_dir), vec!["000001.wal", "MANIFEST"]);
}

#[test]
fn put_then_get() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    let key: Vec<u8> = telemetry_key(12, 3, 1);

    store.put(key.clone(), vec![0xAB; 2000]).unwrap();

    assert_eq!(store.get(&key).unwrap(), Some(vec![0xAB; 2000]));
}

#[test]
fn get_missing_returns_none() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();

    assert_eq!(store.get(&telemetry_key(12, 3, 1)).unwrap(), None);
}

#[test]
fn delete_then_get_returns_none() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    let key: Vec<u8> = telemetry_key(12, 3, 1);

    store.put(key.clone(), vec![0xAB; 2000]).unwrap();
    store.delete(key.clone()).unwrap();

    assert_eq!(store.get(&key).unwrap(), None);
}

#[test]
fn overwrite_returns_newest() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    let key: Vec<u8> = telemetry_key(12, 3, 1);

    store.put(key.clone(), vec![0x01; 100]).unwrap();
    store.put(key.clone(), vec![0x02; 100]).unwrap();

    assert_eq!(store.get(&key).unwrap(), Some(vec![0x02; 100]));
}

#[test]
fn reopen_recovers_puts_and_deletes() {
    let dir: TempDir = TempDir::new().unwrap();
    let key_a: Vec<u8> = telemetry_key(12, 1, 1);
    let key_b: Vec<u8> = telemetry_key(12, 2, 1);
    let key_c: Vec<u8> = telemetry_key(12, 3, 1);

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    store.put(key_a.clone(), vec![1; 50]).unwrap();
    store.put(key_b.clone(), vec![2; 50]).unwrap();
    store.put(key_a.clone(), vec![3; 50]).unwrap();
    store.delete(key_b.clone()).unwrap();
    store.put(key_c.clone(), vec![4; 50]).unwrap();
    drop(store);

    // a restart: the memtable is rebuilt from the WAL
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();

    assert_eq!(store.get(&key_a).unwrap(), Some(vec![3; 50]));
    assert_eq!(store.get(&key_b).unwrap(), None);
    assert_eq!(store.get(&key_c).unwrap(), Some(vec![4; 50]));
}

#[test]
fn reopen_after_torn_tail_keeps_working() {
    let dir: TempDir = TempDir::new().unwrap();
    let key_a: Vec<u8> = telemetry_key(12, 1, 1);
    let key_b: Vec<u8> = telemetry_key(12, 2, 1);

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    store.put(key_a.clone(), vec![1; 50]).unwrap();
    drop(store);

    // crash in the middle of the next append: half a record at the end of the WAL
    let wal_path: PathBuf = dir.path().join(wal_file_name(1));
    let torn_record: Vec<u8> = encode(&Record {
        seq: 2,
        key: key_b.clone(),
        op: Op::Put { value: vec![2; 50] },
    })
    .unwrap();
    let mut wal_bytes: Vec<u8> = fs::read(&wal_path).unwrap();
    wal_bytes.extend_from_slice(&torn_record[..20]);
    fs::write(&wal_path, &wal_bytes).unwrap();

    // the acked write survives, the torn one never happened
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.get(&key_a).unwrap(), Some(vec![1; 50]));
    assert_eq!(store.get(&key_b).unwrap(), None);

    // new writes after recovery are durable too
    store.put(key_b.clone(), vec![5; 50]).unwrap();
    drop(store);
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.get(&key_a).unwrap(), Some(vec![1; 50]));
    assert_eq!(store.get(&key_b).unwrap(), Some(vec![5; 50]));
}

#[test]
fn reopen_with_corrupt_wal_fails() {
    let dir: TempDir = TempDir::new().unwrap();

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    store.put(telemetry_key(12, 1, 1), vec![1; 50]).unwrap();
    store.put(telemetry_key(12, 2, 1), vec![2; 50]).unwrap();
    drop(store);

    // flip a bit in the first record's value, a valid record follows it
    let wal_path: PathBuf = dir.path().join(wal_file_name(1));
    let mut wal_bytes: Vec<u8> = fs::read(&wal_path).unwrap();
    wal_bytes[30] ^= 0x01;
    fs::write(&wal_path, &wal_bytes).unwrap();

    let result = Store::open(dir.path(), Config::default());

    assert!(matches!(
        result,
        Err(StoreError::Wal(WalError::Corruption {
            offset: 0,
            reason: CorruptionReason::CrcMismatch,
        }))
    ));
}

#[test]
fn rejected_put_changes_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    let too_long_key: Vec<u8> = vec![0u8; 17];

    let result = store.put(too_long_key.clone(), vec![1; 50]);

    assert!(matches!(
        result,
        Err(StoreError::Wal(WalError::Size {
            which_field: SizeField::Key,
            ..
        }))
    ));
    // WAL first: the failed append never reached the memtable
    assert_eq!(store.get(&too_long_key).unwrap(), None);
    // and it didn't use up a seq
    assert_eq!(store.last_seq(), 0);

    // and the store still accepts good writes
    store.put(telemetry_key(12, 1, 1), vec![1; 50]).unwrap();
    assert_eq!(
        store.get(&telemetry_key(12, 1, 1)).unwrap(),
        Some(vec![1; 50])
    );
}

#[test]
fn seqs_count_up_from_one() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.last_seq(), 0);

    store.put(telemetry_key(12, 1, 1), vec![1; 50]).unwrap();
    store.delete(telemetry_key(12, 1, 1)).unwrap();
    store.put(telemetry_key(12, 2, 1), vec![2; 50]).unwrap();

    // deletes use a seq too
    assert_eq!(store.last_seq(), 3);
    let seqs: Vec<u64> = wal::replay(&dir.path().join(wal_file_name(1)))
        .unwrap()
        .iter()
        .map(|record| record.seq)
        .collect();
    assert_eq!(seqs, vec![1, 2, 3]);
}

#[test]
fn reopen_continues_seqs() {
    let dir: TempDir = TempDir::new().unwrap();

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    store.put(telemetry_key(12, 1, 1), vec![1; 50]).unwrap();
    store.put(telemetry_key(12, 2, 1), vec![2; 50]).unwrap();
    drop(store);

    // without this, the first write after a restart would reuse seq 1 and replay would
    // reject the whole WAL as out of order
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.last_seq(), 2);
    store.put(telemetry_key(12, 3, 1), vec![3; 50]).unwrap();
    assert_eq!(store.last_seq(), 3);
    drop(store);

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.last_seq(), 3);
    assert_eq!(
        store.get(&telemetry_key(12, 3, 1)).unwrap(),
        Some(vec![3; 50])
    );
}

#[test]
fn swap_happens_before_the_put_that_would_overflow() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();

    // 112 + 112 = 224 bytes, under 300
    put_keys(&store, 0..2);
    assert_eq!(store.sstable_count(), 0);

    // 224 + 112 = 336 would go over: the first two are flushed, the third starts a new memtable
    put_keys(&store, 2..3);
    store.wait_for_flushes();

    assert_eq!(store.sst_entry_counts(), vec![2]);
    assert_eq!(store.active_len(), 1);
    assert!(store.active_size() <= 300);
    assert_keys(&store, 0..3);
}

#[test]
fn empty_memtable_takes_an_oversized_put() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(50)).unwrap();

    // 112 bytes into a 50-byte memtable: goes in anyway, no endless swapping
    put_keys(&store, 0..1);
    assert_eq!(store.sstable_count(), 0);

    // the next one swaps the full memtable out first
    put_keys(&store, 1..2);
    store.wait_for_flushes();
    assert_eq!(store.sstable_count(), 1);
    assert_keys(&store, 0..2);
}

#[test]
fn rejected_put_does_not_trigger_a_flush() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..2);

    // would overflow the memtable, but the key is too long: rejected before the swap
    let result = store.put(vec![0u8; 17], vec![1; 100]);

    assert!(matches!(
        result,
        Err(StoreError::Wal(WalError::Size { .. }))
    ));
    assert_eq!(store.sstable_count(), 0);
    assert_eq!(wal_count(dir.path()), 1);
}

#[test]
fn flush_leaves_one_segment_and_the_sstables() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();

    // 2 keys per memtable: 10 puts = 4 flushes + 2 keys still in the memtable
    put_keys(&store, 0..10);
    store.wait_for_flushes();

    assert_eq!(store.sstable_count(), 4);
    assert_eq!(store.stats().flushes, 4);
    let listed_bytes: u64 = store
        .manifest()
        .sstables
        .iter()
        .map(|sst| sst.file_size)
        .sum();
    assert_eq!(store.stats().flushed_bytes, listed_bytes);
    // 10 puts: an 18-byte record header, a 12-byte key, a 100-byte value
    assert_eq!(store.stats().wal_bytes, 10 * (18 + 12 + 100));
    assert_eq!(wal_count(dir.path()), 1);
    assert_eq!(sst_count(dir.path()), 4);
    assert_eq!(store.manifest().wal_segments, vec![store.active_segment()]);
    assert_eq!(store.manifest().sstables.len(), 4);
    assert_keys(&store, 0..10);
}

#[test]
fn newer_writes_hide_older_sstables() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..6);
    store.wait_for_flushes();
    assert_eq!(store.sstable_count(), 2);

    // key 0 is in the oldest SSTable. overwrite it, delete key 1, both flushed to a newer SSTable
    store.put(nth_key(0), vec![0xEE; 100]).unwrap();
    store.delete(nth_key(1)).unwrap();
    // key 2 overwritten, still only in the memtable
    store.put(nth_key(2), vec![0xDD; 100]).unwrap();

    let check = |store: &Store| {
        assert_eq!(store.get(&nth_key(0)).unwrap(), Some(vec![0xEE; 100]));
        // the tombstone hides the older SSTable's value
        assert_eq!(store.get(&nth_key(1)).unwrap(), None);
        assert_eq!(store.get(&nth_key(2)).unwrap(), Some(vec![0xDD; 100]));
        assert_keys(store, 3..6);
    };
    check(&store);
    store.wait_for_flushes();
    check(&store);
    assert!(store.sstable_count() >= 3);

    // same answers after a restart, when everything comes from disk
    drop(store);
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    check(&store);
}

#[test]
fn reopen_reads_sstables_and_continues_seqs() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..10);
    drop(store);

    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();

    assert_eq!(store.sstable_count(), 4);
    assert_eq!(store.last_seq(), 10);
    assert_keys(&store, 0..10);

    put_keys(&store, 10..11);
    assert_eq!(store.last_seq(), 11);
}

#[test]
fn seqs_continue_when_every_segment_was_flushed() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..2);
    // swap by hand: now the only live segment is empty and every write ends up in an SSTable
    store.swap_memtable();
    drop(store);

    // next seq has to come from the manifest's last_seq, the WAL has nothing
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    assert_eq!(store.last_seq(), 2);
}

// a crash in the middle of a flush: fill one memtable, swap it out, run the flush up to
// some step by hand (no flush thread), drop the store (the "crash"), reopen
fn crash_during_flush(dir: &Path, stop_after: Option<FlushStep>) -> Crash {
    let store: Store = Store::open_without_flush_thread(dir, small_config(10_000));
    put_keys(&store, 0..5);
    store.swap_memtable();
    put_keys(&store, 5..7);
    if let Some(step) = stop_after {
        store.flush_oldest_until(step);
    }
    drop(store);

    // what was on disk at the crash, before open cleans anything up
    let files: Vec<String> = files_in(dir);
    let manifest: Manifest = Manifest::load(dir).unwrap().unwrap();
    let store: Store = Store::open(dir, small_config(10_000)).unwrap();
    Crash {
        files,
        manifest,
        store,
    }
}

struct Crash {
    files: Vec<String>,
    manifest: Manifest,
    store: Store,
}

// after any crash: nothing lost, one SSTable, one live segment, no garbage left
fn assert_recovered(dir: &Path, store: &Store) {
    assert_keys(store, 0..7);
    assert_eq!(store.last_seq(), 7);
    assert_eq!(store.sstable_count(), 1);
    assert_eq!(files_in(dir).len(), 3, "{:?}", files_in(dir));
    assert_eq!(wal_count(dir), 1);
    assert_eq!(sst_count(dir), 1);
}

#[test]
fn crash_before_flush_starts() {
    let dir: TempDir = TempDir::new().unwrap();

    // two live segments at startup: the older one is flushed at open, the newer stays active
    let crash: Crash = crash_during_flush(dir.path(), None);

    assert_eq!(crash.files, vec!["000001.wal", "000002.wal", "MANIFEST"]);
    assert_eq!(crash.manifest.wal_segments, vec![1, 2]);
    assert_recovered(dir.path(), &crash.store);
    assert_eq!(crash.store.active_len(), 2);
}

#[test]
fn crash_after_sstable_written() {
    let dir: TempDir = TempDir::new().unwrap();

    // the SSTable isn't in the manifest: deleted as an orphan, the segment is replayed and flushed again
    let crash: Crash = crash_during_flush(dir.path(), Some(FlushStep::WriteSstable));

    assert_eq!(
        crash.files,
        vec!["000001.wal", "000002.wal", "000003.sst", "MANIFEST"]
    );
    assert_eq!(crash.manifest.wal_segments, vec![1, 2]);
    assert!(crash.manifest.sstables.is_empty());
    assert_recovered(dir.path(), &crash.store);
}

#[test]
fn crash_after_manifest_saved() {
    let dir: TempDir = TempDir::new().unwrap();

    // the old segment is still on disk but unlisted: deleted, not replayed
    let crash: Crash = crash_during_flush(dir.path(), Some(FlushStep::SaveManifest));

    // same files as a crash after step 1, the difference is what the manifest says
    assert_eq!(
        crash.files,
        vec!["000001.wal", "000002.wal", "000003.sst", "MANIFEST"]
    );
    assert_eq!(crash.manifest.wal_segments, vec![2]);
    assert_eq!(crash.manifest.sstables[0].file_number, 3);
    assert_recovered(dir.path(), &crash.store);
}

#[test]
fn crash_after_segment_deleted() {
    let dir: TempDir = TempDir::new().unwrap();

    let crash: Crash = crash_during_flush(dir.path(), Some(FlushStep::DeleteSegment));

    assert_eq!(crash.files, vec!["000002.wal", "000003.sst", "MANIFEST"]);
    assert_recovered(dir.path(), &crash.store);
}

#[test]
fn reads_see_a_frozen_memtable_mid_flush() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), small_config(10_000));
    put_keys(&store, 0..5);
    store.swap_memtable();

    // before step 4 the data is only in the frozen memtable (and an SSTable reads don't use yet)
    store.flush_oldest_until(FlushStep::DeleteSegment);
    assert_eq!(store.sstable_count(), 0);
    assert_eq!(store.frozen_count(), 1);
    assert_keys(&store, 0..5);
}

#[test]
fn failed_flush_is_retried() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    store.fail_next_flushes(2);

    // swaps, the flush fails twice, the third attempt works
    put_keys(&store, 0..3);
    store.wait_for_flushes();

    assert!(!store.is_failed());
    assert_eq!(store.stats().failed_flush_attempts, 2);
    assert_eq!(store.stats().flushes, 1);
    assert_eq!(store.sstable_count(), 1);
    // the failed attempts left nothing behind
    assert_eq!(sst_count(dir.path()), 1);
    assert_eq!(files_in(dir.path()).len(), 3, "{:?}", files_in(dir.path()));
    assert_keys(&store, 0..3);
}

#[test]
fn store_fails_after_max_flush_attempts() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    store.fail_next_flushes(3);

    // the put that swaps still works: the flush runs in the background
    put_keys(&store, 0..3);
    store.wait_for_flushes();

    assert!(store.is_failed());
    assert_eq!(store.stats().failed_flush_attempts, 3);
    // no more writes, but reads still work, the first two from the frozen memtable
    assert!(matches!(
        store.put(nth_key(3), vec![3; 100]),
        Err(StoreError::Failed)
    ));
    assert_keys(&store, 0..3);
    // close hands back the error that failed the store
    assert!(matches!(store.close(), Err(StoreError::Io(_))));
    drop(store);

    // a restart replays both segments, nothing acked is lost and writes work again
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    assert_keys(&store, 0..3);
    put_keys(&store, 3..5);
    assert_keys(&store, 0..5);
}

#[test]
fn missing_manifest_with_store_files_fails_open() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..5);
    drop(store);
    fs::remove_file(dir.path().join(MANIFEST_FILE_NAME)).unwrap();
    let files_before: Vec<String> = files_in(dir.path());

    let result = Store::open(dir.path(), small_config(300));

    // refuses instead of treating it as a new store and deleting every file
    assert!(matches!(result, Err(StoreError::MissingManifest)));
    assert_eq!(files_in(dir.path()), files_before);
}

#[test]
fn old_single_wal_file_without_manifest_fails_open() {
    let dir: TempDir = TempDir::new().unwrap();
    fs::write(dir.path().join("wal.log"), b"old data").unwrap();

    assert!(matches!(
        Store::open(dir.path(), Config::default()),
        Err(StoreError::MissingManifest)
    ));
}

#[test]
fn leftover_tmp_from_first_open_is_cleaned_up() {
    let dir: TempDir = TempDir::new().unwrap();
    // crash during the very first manifest save
    fs::write(dir.path().join("MANIFEST.tmp"), b"half").unwrap();

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();

    assert_eq!(files_in(dir.path()), vec!["000001.wal", "MANIFEST"]);
    assert_eq!(store.last_seq(), 0);
}

#[test]
fn sstable_with_the_wrong_size_fails_open() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..3);
    store.wait_for_flushes();
    let file_number: u64 = store.manifest().sstables[0].file_number;
    drop(store);

    let path: PathBuf = dir.path().join(sst_file_name(file_number));
    let mut bytes: Vec<u8> = fs::read(&path).unwrap();
    bytes.pop();
    fs::write(&path, &bytes).unwrap();

    assert!(matches!(
        Store::open(dir.path(), small_config(300)),
        Err(StoreError::SstSizeMismatch { file_number: n, .. }) if n == file_number
    ));
}

#[test]
fn unlisted_files_are_deleted_at_open() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    put_keys(&store, 0..3);
    drop(store);
    let live_files: Vec<String> = files_in(dir.path());

    // garbage a crash could leave behind, with numbers the store won't hand out again soon
    for name in ["000050.sst", "000051.wal", "000052.sst.tmp", "MANIFEST.tmp"] {
        fs::write(dir.path().join(name), b"x").unwrap();
    }
    // not a store file: left alone
    fs::write(dir.path().join("notes.txt"), b"x").unwrap();

    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();

    let mut expected: Vec<String> = live_files;
    expected.push("notes.txt".to_string());
    expected.sort();
    assert_eq!(files_in(dir.path()), expected);
    assert_keys(&store, 0..3);
}

// ---- PR 3b: background flush and sharing across threads ----

#[test]
fn store_is_send_and_sync() {
    // compile-time check: Arc<Store> can be handed to other threads
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Store>();
}

#[test]
fn flush_runs_in_the_background() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    store.pause_flush(true);

    // the put that swaps returns right away, it doesn't wait for the flush
    put_keys(&store, 0..3);
    assert_eq!(store.frozen_count(), 1);
    assert_eq!(store.sstable_count(), 0);
    // the frozen memtable is readable while it waits
    assert_keys(&store, 0..3);

    store.pause_flush(false);
    store.wait_for_flushes();
    assert_eq!(store.sstable_count(), 1);
    assert_eq!(store.frozen_count(), 0);
    assert_keys(&store, 0..3);
}

#[test]
fn put_waits_while_the_queue_is_full_and_reads_keep_going() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(Store::open(dir.path(), small_config(300)).unwrap());
    store.pause_flush(true);
    // fills the active memtable, swaps it into the queue (1 of max 1), fills the next one
    put_keys(&store, 0..4);
    assert_eq!(store.frozen_count(), 1);

    // this put needs another swap, but there's no room in the queue
    let (done_sender, done_receiver) = mpsc::channel();
    let writer_store: Arc<Store> = store.clone();
    let writer = thread::spawn(move || {
        writer_store.put(nth_key(4), vec![4; 100]).unwrap();
        done_sender.send(()).unwrap();
    });

    assert!(
        done_receiver
            .recv_timeout(Duration::from_millis(200))
            .is_err(),
        "put should wait for queue space"
    );
    // a waiting writer holds only the WAL lock: reads are not blocked
    let reader_store: Arc<Store> = store.clone();
    within(5, move || assert_keys(&reader_store, 0..4));

    // the flush frees the slot and the waiting put goes through
    store.pause_flush(false);
    done_receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("put never woke up");
    writer.join().unwrap();

    store.wait_for_flushes();
    assert_eq!(store.stats().stalls, 1);
    assert!(store.stats().stall_time >= Duration::from_millis(200));
    assert_keys(&store, 0..5);
}

#[test]
fn waiting_put_wakes_up_when_the_store_fails() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(Store::open(dir.path(), small_config(300)).unwrap());
    store.pause_flush(true);
    put_keys(&store, 0..4);

    let writer_store: Arc<Store> = store.clone();
    let writer = thread::spawn(move || writer_store.put(nth_key(4), vec![4; 100]));
    thread::sleep(Duration::from_millis(50));

    // every attempt fails: the store gives up, and the waiting put must not wait forever
    store.fail_next_flushes(3);
    store.pause_flush(false);
    let result = within(5, move || writer.join().unwrap());

    assert!(matches!(result, Err(StoreError::Failed)));
    assert_keys(&store, 0..4);
}

#[test]
fn waiting_put_wakes_up_on_close() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Arc<Store> = Arc::new(Store::open(dir.path(), small_config(300)).unwrap());
    store.pause_flush(true);
    put_keys(&store, 0..4);

    let writer_store: Arc<Store> = store.clone();
    let writer = thread::spawn(move || writer_store.put(nth_key(4), vec![4; 100]));
    thread::sleep(Duration::from_millis(50));

    // close waits for the queued flush, which is paused, so run it on its own thread
    let closer_store: Arc<Store> = store.clone();
    let closer = thread::spawn(move || closer_store.close());

    let result = within(5, move || writer.join().unwrap());
    assert!(matches!(result, Err(StoreError::Closed)));

    store.pause_flush(false);
    within(5, move || closer.join().unwrap()).unwrap();
}

#[test]
fn close_finishes_queued_flushes_and_refuses_writes() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    store.pause_flush(true);
    put_keys(&store, 0..3);
    assert_eq!(store.frozen_count(), 1);
    store.pause_flush(false);

    store.close().unwrap();

    // the queue was flushed before the thread stopped
    assert_eq!(store.frozen_count(), 0);
    assert_eq!(store.sstable_count(), 1);
    assert!(matches!(
        store.put(nth_key(3), vec![3; 100]),
        Err(StoreError::Closed)
    ));
    assert_keys(&store, 0..3);
    // a second close is fine
    store.close().unwrap();
    drop(store);

    // only the active segment is replayed after a restart
    assert_eq!(wal_count(dir.path()), 1);
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();
    assert_keys(&store, 0..3);
}

#[test]
fn out_of_order_flush_still_reads_the_newest_value() {
    let dir: TempDir = TempDir::new().unwrap();
    let config: Config = Config {
        memtable: MemtableConfig {
            flush_threshold_bytes: 300,
            max_frozen: 2,
        },
        flush: FlushConfig {
            max_attempts: 3,
            // A's retry never comes by itself during the test: retry_now releases it once B
            // has flushed. a short backoff made this a race against slow CI machines
            retry_backoff_ms: 600_000,
        },
        ..Config::default()
    };
    let store: Arc<Store> = Arc::new(Store::open(dir.path(), config.clone()).unwrap());

    // memtable A: key 0 = old value. its first flush attempt fails, its retry waits
    store.fail_next_flushes(1);
    store.put(nth_key(0), vec![0xAA; 100]).unwrap();
    store.put(nth_key(1), vec![1; 100]).unwrap();
    // memtable B: key 0 = new value. swapped in, flushed while A waits out its retry
    store.put(nth_key(0), vec![0xBB; 100]).unwrap();
    store.put(nth_key(2), vec![2; 100]).unwrap();
    // swaps B out
    store.put(nth_key(3), vec![3; 100]).unwrap();

    // B flushes on its own, A is still waiting
    let waiting: Arc<Store> = store.clone();
    within(10, move || {
        while waiting.sstable_count() < 1 {
            thread::sleep(Duration::from_millis(1));
        }
    });
    assert_eq!(
        store.frozen_count(),
        1,
        "A should still be waiting to retry"
    );
    assert_eq!(store.stats().failed_flush_attempts, 1);

    // now A's retry
    store.retry_now();
    let flushing: Arc<Store> = store.clone();
    within(10, move || flushing.wait_for_flushes());

    // B got the lower file number (flushed first), A the higher one. reads order by seq
    let manifest: Manifest = store.manifest();
    assert_eq!(manifest.sstables.len(), 2);
    let flushed_first: &SstMeta = &manifest.sstables[0];
    let flushed_second: &SstMeta = &manifest.sstables[1];
    assert!(flushed_first.file_number < flushed_second.file_number);
    assert!(
        flushed_first.max_seq > flushed_second.max_seq,
        "B should flush before A"
    );

    assert_eq!(store.get(&nth_key(0)).unwrap(), Some(vec![0xBB; 100]));
    store.close().unwrap();
    drop(store);

    // same answer when the SSTables are opened from the manifest
    let store: Store = Store::open(dir.path(), config).unwrap();
    assert_eq!(store.get(&nth_key(0)).unwrap(), Some(vec![0xBB; 100]));
    assert_eq!(store.get(&nth_key(1)).unwrap(), Some(vec![1; 100]));
}

#[test]
fn many_threads_put_and_get_at_once() {
    let dir: TempDir = TempDir::new().unwrap();
    let path: PathBuf = dir.path().to_path_buf();
    // ~9 entries per memtable: lots of swaps, stalls, and flushes while the threads run
    let store: Arc<Store> = Arc::new(Store::open(&path, small_config(1_000)).unwrap());
    const WRITERS: usize = 4;
    const PUTS_PER_WRITER: usize = 40;

    let run_store: Arc<Store> = store.clone();
    within(60, move || {
        let mut handles = Vec::new();
        for writer in 0..WRITERS {
            let store: Arc<Store> = run_store.clone();
            handles.push(thread::spawn(move || {
                for i in 0..PUTS_PER_WRITER {
                    let n: usize = writer * PUTS_PER_WRITER + i;
                    store.put(nth_key(n), vec![n as u8; 100]).unwrap();
                    // read back our own write right away: it must be there
                    assert_eq!(store.get(&nth_key(n)).unwrap(), Some(vec![n as u8; 100]));
                }
            }));
        }
        // readers in the background: whatever they find must be the right value
        for _ in 0..2 {
            let store: Arc<Store> = run_store.clone();
            handles.push(thread::spawn(move || {
                for n in 0..WRITERS * PUTS_PER_WRITER {
                    if let Some(value) = store.get(&nth_key(n)).unwrap() {
                        assert_eq!(value, vec![n as u8; 100]);
                    }
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
    });

    let total: usize = WRITERS * PUTS_PER_WRITER;
    store.wait_for_flushes();
    assert!(store.sstable_count() > 5);
    assert_eq!(store.last_seq(), total as u64);
    assert_keys(&store, 0..total);
    drop(store);

    let store: Store = Store::open(&path, small_config(1_000)).unwrap();
    assert_keys(&store, 0..total);
}

#[test]
fn dropping_the_last_arc_stops_the_flush_thread() {
    let dir: TempDir = TempDir::new().unwrap();
    let path: PathBuf = dir.path().to_path_buf();
    let store: Arc<Store> = Arc::new(Store::open(&path, small_config(300)).unwrap());
    put_keys(&store, 0..10);

    // drop runs close: the queue is flushed and the thread joined, no hang
    within(5, move || drop(store));

    let store: Store = Store::open(&path, small_config(300)).unwrap();
    assert_keys(&store, 0..10);
    assert_eq!(wal_count(&path), 1);
}

// ---------- scan (md/SCAN.md) ----------

// what scan should return for the nth_key indexes in keys, with put_keys' values
fn expected(keys: impl IntoIterator<Item = usize>) -> Vec<KeyValue> {
    keys.into_iter()
        .map(|i| KeyValue {
            key: nth_key(i),
            value: vec![i as u8; 100],
        })
        .collect()
}

fn put_one(store: &Store, i: usize) {
    store.put(nth_key(i), vec![i as u8; 100]).unwrap();
}

// the active memtable becomes an SSTable: swap it out, run the whole flush by hand
fn flush_active(store: &Store) {
    store.swap_memtable();
    store.flush_oldest_until(FlushStep::Install);
}

#[test]
fn scan_of_an_empty_store_or_range_is_empty() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(store.scan(&nth_key(0), &nth_key(10)).unwrap(), vec![]);

    put_keys(&store, 0..10);
    // end == start: empty. end < start: empty, not a panic (BTreeMap::range would panic)
    assert_eq!(store.scan(&nth_key(5), &nth_key(5)).unwrap(), vec![]);
    assert_eq!(store.scan(&nth_key(7), &nth_key(2)).unwrap(), vec![]);
}

#[test]
fn scan_includes_start_and_excludes_end() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    put_keys(&store, 0..10);

    assert_eq!(
        store.scan(&nth_key(2), &nth_key(7)).unwrap(),
        expected(2..7)
    );
    // the whole store
    assert_eq!(store.scan(&[], &[0xFF; 16]).unwrap(), expected(0..10));
}

#[test]
fn scan_merges_every_layer_in_key_order() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
    // keys interleaved across the layers, so the merge has to pick from each in turn
    for i in [0, 3, 6] {
        put_one(&store, i);
    }
    flush_active(&store);
    for i in [1, 4, 7] {
        put_one(&store, i);
    }
    store.swap_memtable();
    for i in [2, 5, 8] {
        put_one(&store, i);
    }
    assert_eq!(store.sstable_count(), 1);
    assert_eq!(store.frozen_count(), 1);
    assert_eq!(store.active_len(), 3);

    assert_eq!(
        store.scan(&nth_key(0), &nth_key(9)).unwrap(),
        expected(0..9)
    );
}

#[test]
fn scan_returns_the_newest_value() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
    let key: Vec<u8> = nth_key(0);
    let newest = |store: &Store| -> Vec<u8> {
        let results: Vec<KeyValue> = store.scan(&nth_key(0), &nth_key(2)).unwrap();
        assert_eq!(results.len(), 2, "one entry per key, older versions hidden");
        assert_eq!(
            results[1],
            expected([1])[0],
            "untouched key keeps its value"
        );
        results[0].value.clone()
    };

    store.put(key.clone(), vec![1; 10]).unwrap();
    put_one(&store, 1);
    flush_active(&store);
    assert_eq!(newest(&store), vec![1; 10]);

    // newer in a frozen memtable than in the SSTable
    store.put(key.clone(), vec![2; 10]).unwrap();
    store.swap_memtable();
    assert_eq!(newest(&store), vec![2; 10]);

    // newer in the active memtable than in both
    store.put(key.clone(), vec![3; 10]).unwrap();
    assert_eq!(newest(&store), vec![3; 10]);
}

#[test]
fn scan_hides_deleted_keys_in_every_layer() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
    put_keys(&store, 0..3);
    flush_active(&store);
    let scan_all = |store: &Store| store.scan(&nth_key(0), &nth_key(3)).unwrap();

    // the value is in an SSTable, the tombstone in the active memtable
    store.delete(nth_key(1)).unwrap();
    assert_eq!(scan_all(&store), expected([0, 2]));

    // tombstone in a frozen memtable
    store.swap_memtable();
    assert_eq!(scan_all(&store), expected([0, 2]));

    // tombstone in a newer SSTable than the value
    store.flush_oldest_until(FlushStep::Install);
    assert_eq!(store.sstable_count(), 2);
    assert_eq!(scan_all(&store), expected([0, 2]));
}

#[test]
fn scan_skips_sstables_outside_the_range() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
    // file A holds keys 0..3: its last_key is the scan's start, so it has to be read
    put_keys(&store, 0..3);
    flush_active(&store);
    // file C holds keys 5..8: its first_key is the scan's end, which is excluded
    put_keys(&store, 5..8);
    flush_active(&store);
    put_keys(&store, 3..5);

    // break C's first data block on disk. if the scan read C at all, it would fail
    let file_c: PathBuf = store.sst_paths()[0].clone();
    let mut file: fs::File = fs::OpenOptions::new().write(true).open(&file_c).unwrap();
    file.write_all(&[0xFF; 16]).unwrap();
    file.sync_all().unwrap();
    // check the damage is real: a scan that does overlap C fails
    let result = store.scan(&nth_key(5), &nth_key(8));
    assert!(
        matches!(result, Err(StoreError::Merge(MergeError::Sst(_)))),
        "{result:?}"
    );

    assert_eq!(
        store.scan(&nth_key(2), &nth_key(5)).unwrap(),
        expected(2..5)
    );
}

#[test]
fn scan_is_correct_at_every_flush_step() {
    for step in [
        FlushStep::WriteSstable,
        FlushStep::SaveManifest,
        FlushStep::DeleteSegment,
        FlushStep::Install,
    ] {
        let dir: TempDir = TempDir::new().unwrap();
        let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
        put_keys(&store, 0..5);
        store.swap_memtable();
        put_keys(&store, 5..7);
        store.flush_oldest_until(step);

        // every key exactly once, whichever layer it's in at this step
        assert_eq!(
            store.scan(&nth_key(0), &nth_key(7)).unwrap(),
            expected(0..7),
            "after {step:?}"
        );
    }
}

#[test]
fn scan_result_does_not_change_after_later_writes() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    put_keys(&store, 0..3);

    let before: Vec<KeyValue> = store.scan(&nth_key(0), &nth_key(5)).unwrap();
    put_keys(&store, 3..5);
    store.delete(nth_key(0)).unwrap();

    assert_eq!(before, expected(0..3));
    assert_eq!(
        store.scan(&nth_key(0), &nth_key(5)).unwrap(),
        expected(1..5)
    );
}

#[test]
fn scan_of_one_sector_returns_only_its_chunks() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open_without_flush_thread(dir.path(), Config::default());
    let value = |lap: u16, sector: u8, chunk: u16| vec![lap as u8, sector, chunk as u8];
    // laps 1-3, sectors 1-3, chunks 0-3. lap 1 and 2 in an SSTable, lap 3 in the memtable
    for lap in 1..=3u16 {
        for sector in 1..=3u8 {
            for chunk in 0..4u16 {
                store
                    .put(telemetry_key(lap, sector, chunk), value(lap, sector, chunk))
                    .unwrap();
            }
        }
        if lap == 2 {
            flush_active(&store);
        }
    }

    // lap 2 sector 2: from its chunk 0 up to sector 3's chunk 0
    let results: Vec<KeyValue> = store
        .scan(&telemetry_key(2, 2, 0), &telemetry_key(2, 3, 0))
        .unwrap();
    let want: Vec<KeyValue> = (0..4u16)
        .map(|chunk| KeyValue {
            key: telemetry_key(2, 2, chunk),
            value: value(2, 2, chunk),
        })
        .collect();
    assert_eq!(results, want);

    // the whole of lap 3, in the memtable: 3 sectors x 4 chunks
    let lap_3: Vec<KeyValue> = store
        .scan(&telemetry_key(3, 1, 0), &telemetry_key(4, 1, 0))
        .unwrap();
    assert_eq!(lap_3.len(), 12);
}

#[test]
fn scans_and_puts_from_many_threads() {
    const WRITERS: usize = 4;
    const PUTS_PER_WRITER: usize = 50;
    let dir: TempDir = TempDir::new().unwrap();
    // small memtables: flushes run in the background while the scans do
    let store: Arc<Store> = Arc::new(Store::open(dir.path(), small_config(1_000)).unwrap());

    let run_store: Arc<Store> = store.clone();
    within(30, move || {
        let mut handles: Vec<JoinHandle<()>> = Vec::new();
        for writer in 0..WRITERS {
            let store: Arc<Store> = run_store.clone();
            handles.push(thread::spawn(move || {
                for n in 0..PUTS_PER_WRITER {
                    put_one(&store, writer * PUTS_PER_WRITER + n);
                }
            }));
        }
        for _ in 0..2 {
            let store: Arc<Store> = run_store.clone();
            handles.push(thread::spawn(move || {
                for _ in 0..20 {
                    let results: Vec<KeyValue> = store
                        .scan(&nth_key(0), &nth_key(WRITERS * PUTS_PER_WRITER))
                        .unwrap();
                    // sorted, no key twice, every value the one put_one writes
                    for pair in results.windows(2) {
                        assert!(pair[0].key < pair[1].key);
                    }
                    for entry in &results {
                        assert_eq!(entry.value.len(), 100);
                        assert!(entry.value.iter().all(|byte| *byte == entry.value[0]));
                    }
                }
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
    });

    let total: usize = WRITERS * PUTS_PER_WRITER;
    assert_eq!(
        store.scan(&nth_key(0), &nth_key(total)).unwrap(),
        expected(0..total)
    );
}

// ---- levels (PR 4c-1) ----

fn put_op(value: &[u8]) -> Op {
    Op::Put {
        value: value.to_vec(),
    }
}

// one SSTable of a hand-made store: its level, and its entries in key order
type PlannedSst = (u8, Vec<(Vec<u8>, u64, Op)>);

// writes the SSTables and a manifest that lists them at the given levels, then opens the
// store. how these tests put files in L1 and deeper before compaction exists
fn open_with_levels(dir: &Path, planned: Vec<PlannedSst>) -> Store {
    let mut manifest: Manifest = Manifest::new();
    for (level, entries) in planned {
        let file_number: u64 = manifest.new_file_number();
        let path: PathBuf = dir.join(sst_file_name(file_number));
        let mut writer: SstWriter = SstWriter::create(&path, &SstableConfig::default()).unwrap();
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
    // the levels stay as planned: no compaction thread
    let mut config: Config = Config::default();
    config.compaction.auto = false;
    Store::open(dir, config).unwrap()
}

#[test]
fn flushes_land_in_level_0() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), small_config(300)).unwrap();

    put_keys(&store, 0..10);
    store.wait_for_flushes();

    assert_eq!(store.level_counts(), vec![4, 0, 0, 0, 0, 0, 0]);
    assert!(store.manifest().sstables.iter().all(|sst| sst.level == 0));
}

#[test]
fn level_counts_of_a_new_store() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();

    assert_eq!(store.level_counts(), vec![0; LEVELS]);
    assert_eq!(store.sstable_count(), 0);
}

#[test]
fn levels_survive_reopen() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (0, vec![(nth_key(0), 5, put_op(b"a"))]),
            (2, vec![(nth_key(1), 3, put_op(b"b"))]),
            (2, vec![(nth_key(2), 2, put_op(b"c"))]),
            (6, vec![(nth_key(3), 1, put_op(b"d"))]),
        ],
    );
    assert_eq!(store.level_counts(), vec![1, 0, 2, 0, 0, 0, 1]);
    assert_eq!(store.sstable_count(), 4);
    store.close().unwrap();
    drop(store);

    let store: Store = Store::open(dir.path(), Config::default()).unwrap();

    assert_eq!(store.level_counts(), vec![1, 0, 2, 0, 0, 0, 1]);
    assert_eq!(store.get(&nth_key(3)).unwrap(), Some(b"d".to_vec()));
}

#[test]
fn get_goes_level_by_level_not_by_max_seq() {
    // K was written at seq 10 and sank to L2, then rewritten at seq 20 (now in L1). J, written
    // at seq 30, was later compacted into the same L2 file, so that file's max_seq (30) is
    // above the L1 file's (20). searched by max_seq the L2 file comes first: K's old value
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = nth_key(1);
    let j: Vec<u8> = nth_key(2);
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (1, vec![(k.clone(), 20, put_op(b"new"))]),
            (
                2,
                vec![
                    (k.clone(), 10, put_op(b"old")),
                    (j.clone(), 30, put_op(b"j")),
                ],
            ),
        ],
    );

    assert_eq!(store.get(&k).unwrap(), Some(b"new".to_vec()));
    assert_eq!(store.get(&j).unwrap(), Some(b"j".to_vec()));
    // scan was already right: the merge picks the highest seq whatever the file order
    let values: Vec<Vec<u8>> = store
        .scan(&nth_key(0), &nth_key(5))
        .unwrap()
        .into_iter()
        .map(|kv| kv.value)
        .collect();
    assert_eq!(values, vec![b"new".to_vec(), b"j".to_vec()]);
}

#[test]
fn a_tombstone_in_a_higher_level_hides_the_value_below() {
    // same shape as above, the newer version of K is a delete
    let dir: TempDir = TempDir::new().unwrap();
    let k: Vec<u8> = nth_key(1);
    let j: Vec<u8> = nth_key(2);
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (1, vec![(k.clone(), 20, Op::Delete)]),
            (
                2,
                vec![
                    (k.clone(), 10, put_op(b"old")),
                    (j.clone(), 30, put_op(b"j")),
                ],
            ),
        ],
    );

    assert_eq!(store.get(&k).unwrap(), None);
    assert_eq!(store.scan(&k, &j).unwrap(), vec![]);
}

#[test]
fn level_0_is_read_before_level_1() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (1, vec![(nth_key(1), 1, put_op(b"older"))]),
            (0, vec![(nth_key(1), 2, put_op(b"newer"))]),
        ],
    );

    assert_eq!(store.get(&nth_key(1)).unwrap(), Some(b"newer".to_vec()));
}

#[test]
fn level_0_files_are_read_newest_first() {
    // L0 files may overlap: the newest max_seq wins, wherever it's listed in the manifest
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (0, vec![(nth_key(1), 7, put_op(b"newest"))]),
            (
                0,
                vec![
                    (nth_key(0), 2, put_op(b"x")),
                    (nth_key(1), 3, put_op(b"oldest")),
                ],
            ),
            (
                0,
                vec![
                    (nth_key(1), 5, put_op(b"middle")),
                    (nth_key(4), 6, put_op(b"y")),
                ],
            ),
        ],
    );

    assert_eq!(store.get(&nth_key(1)).unwrap(), Some(b"newest".to_vec()));
    assert_eq!(store.get(&nth_key(0)).unwrap(), Some(b"x".to_vec()));
    assert_eq!(store.get(&nth_key(4)).unwrap(), Some(b"y".to_vec()));
}

#[test]
fn get_finds_the_one_file_in_a_level_that_can_hold_the_key() {
    // 8 side-by-side files in L3, each with keys 10i and 10i + 2. listed out of order in the
    // manifest, so the store has to sort them itself
    let dir: TempDir = TempDir::new().unwrap();
    let order: [usize; 8] = [5, 2, 7, 0, 3, 6, 1, 4];
    let planned: Vec<PlannedSst> = order
        .iter()
        .map(|&i| {
            (
                3,
                vec![
                    (nth_key(10 * i), 1, put_op(&[i as u8, 0])),
                    (nth_key(10 * i + 2), 1, put_op(&[i as u8, 2])),
                ],
            )
        })
        .collect();
    let store: Store = open_with_levels(dir.path(), planned);
    assert_eq!(store.level_counts(), vec![0, 0, 0, 8, 0, 0, 0]);

    for i in 0..8 {
        assert_eq!(store.get(&nth_key(10 * i)).unwrap(), Some(vec![i as u8, 0]));
        assert_eq!(
            store.get(&nth_key(10 * i + 2)).unwrap(),
            Some(vec![i as u8, 2])
        );
        // inside a file's range but not in it
        assert_eq!(store.get(&nth_key(10 * i + 1)).unwrap(), None);
        // in the gap between two files
        assert_eq!(store.get(&nth_key(10 * i + 5)).unwrap(), None);
    }
    // before the first file and after the last one
    assert_eq!(store.get(&[0x00]).unwrap(), None);
    assert_eq!(store.get(&[0xFF; 12]).unwrap(), None);
    // the level's files in key order
    let paths: Vec<PathBuf> = store.sst_paths();
    let expected: Vec<PathBuf> = (0..8)
        .map(|i| {
            let position: usize = order.iter().position(|&o| o == i).unwrap();
            dir.path().join(sst_file_name(position as u64 + 1))
        })
        .collect();
    assert_eq!(paths, expected);
}

#[test]
fn scan_reads_every_level() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (0, vec![(nth_key(0), 9, put_op(b"0"))]),
            (1, vec![(nth_key(1), 8, put_op(b"1"))]),
            (
                4,
                vec![(nth_key(2), 7, put_op(b"2")), (nth_key(3), 6, put_op(b"3"))],
            ),
            (6, vec![(nth_key(4), 1, put_op(b"4"))]),
        ],
    );

    let values: Vec<Vec<u8>> = store
        .scan(&nth_key(0), &nth_key(10))
        .unwrap()
        .into_iter()
        .map(|kv| kv.value)
        .collect();

    assert_eq!(
        values,
        vec![
            b"0".to_vec(),
            b"1".to_vec(),
            b"2".to_vec(),
            b"3".to_vec(),
            b"4".to_vec()
        ]
    );
}

#[test]
fn drop_ranges_looks_in_every_level() {
    // session 1's keys sit in L0, L3 and L6, session 2's in L3 next to them
    let dir: TempDir = TempDir::new().unwrap();
    let session = |session: u8, i: u8| vec![0x01, 0x00, 0x00, 0x00, session, i];
    let store: Store = open_with_levels(
        dir.path(),
        vec![
            (0, vec![(session(1, 1), 4, put_op(b"a"))]),
            (3, vec![(session(1, 2), 3, put_op(b"b"))]),
            (3, vec![(session(2, 1), 2, put_op(b"keep"))]),
            (6, vec![(session(1, 3), 1, put_op(b"c"))]),
        ],
    );

    let info: DropInfo = store
        .drop_ranges(&[(session(1, 0), session(2, 0))])
        .unwrap();

    assert_eq!(info.files, 3);
    assert_eq!(store.level_counts(), vec![0, 0, 0, 1, 0, 0, 0]);
    assert_eq!(store.get(&session(1, 2)).unwrap(), None);
    assert_eq!(store.get(&session(1, 3)).unwrap(), None);
    assert_eq!(store.get(&session(2, 1)).unwrap(), Some(b"keep".to_vec()));
    assert_eq!(store.manifest().sstables.len(), 1);
}

#[test]
fn drop_ranges_refuses_a_straddling_file_in_a_deep_level() {
    let dir: TempDir = TempDir::new().unwrap();
    let session = |session: u8, i: u8| vec![0x01, 0x00, 0x00, 0x00, session, i];
    let store: Store = open_with_levels(
        dir.path(),
        vec![(
            5,
            vec![
                (session(1, 1), 1, put_op(b"a")),
                (session(2, 1), 1, put_op(b"b")),
            ],
        )],
    );

    assert!(matches!(
        store.drop_ranges(&[(session(1, 0), session(2, 0))]),
        Err(StoreError::Drop(DropError::Straddles))
    ));
    assert_eq!(store.level_counts(), vec![0, 0, 0, 0, 0, 1, 0]);
}

#[test]
fn ingest_refuses_overlap_with_a_deep_level() {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = open_with_levels(dir.path(), vec![(4, vec![(nth_key(5), 1, put_op(b"x"))])]);

    let mut ingest: Ingest<'_> = store.begin_ingest().unwrap();
    for i in 4..7 {
        ingest.put(nth_key(i), b"new".to_vec()).unwrap();
    }

    assert!(matches!(
        ingest.commit(),
        Err(StoreError::Ingest(IngestError::Overlaps))
    ));
    assert_eq!(store.get(&nth_key(5)).unwrap(), Some(b"x".to_vec()));
}
