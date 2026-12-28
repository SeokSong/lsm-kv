// property tests: random sequences of operations against a BTreeMap that says what the store
// must hold. after every operation the whole store is compared with the model. proptest shrinks
// a failing sequence to the shortest one that still fails, and saves it in
// proptest-regressions/ so it runs first from then on.
//
//   cargo test -p lsm-kv proptests                          256 sequences (the default)
//   PROPTEST_CASES=5000 cargo test -p lsm-kv proptests      more
//
// flushes and compactions run only when an operation says so (no threads), so a failing
// sequence replays exactly. crashes are acted out the way the crash tests do it: stop after a
// step, drop the store, open it again
use super::compaction::CompactStep;
use super::*;
use crate::config::{Config, MemtableConfig, SstableConfig};
use proptest::prelude::*;
use std::collections::BTreeMap;
use tempfile::TempDir;

type Model = BTreeMap<Vec<u8>, Vec<u8>>;

// namespace (1 or 2) | session (4) | n (2): 7 bytes. few keys, so operations keep hitting the
// same ones. split_prefix_len 5 = namespace + session, as in the app
fn key(namespace: u8, session: u32, n: u16) -> Vec<u8> {
    let mut key: Vec<u8> = vec![namespace];
    key.extend_from_slice(&session.to_be_bytes());
    key.extend_from_slice(&n.to_be_bytes());
    key
}

// [start, end) of one session
fn session_range(namespace: u8, session: u32) -> (Vec<u8>, Vec<u8>) {
    let mut start: Vec<u8> = vec![namespace];
    start.extend_from_slice(&session.to_be_bytes());
    let mut end: Vec<u8> = vec![namespace];
    end.extend_from_slice(&(session + 1).to_be_bytes());
    (start, end)
}

#[derive(Debug, Clone)]
enum Op {
    Put {
        key: Vec<u8>,
        value: Vec<u8>,
    },
    Delete {
        key: Vec<u8>,
    },
    Get {
        key: Vec<u8>,
    },
    Scan {
        start: Vec<u8>,
        end: Vec<u8>,
    },
    // the active memtable becomes an L0 file
    Flush,
    // the same, but the process dies after this step of the flush
    CrashDuringFlush(FlushStep),
    CompactOnce,
    // the process dies after this step of a compaction
    CrashDuringCompaction(CompactStep),
    CompactNow,
    // close and open again
    Reopen,
    // drop_ranges of one session. may be refused (unflushed, or a file with other sessions in
    // it): then nothing may change
    DropSession {
        namespace: u8,
        session: u32,
    },
    // a bulk load of one session. refused if anything is in its range already
    Ingest {
        namespace: u8,
        session: u32,
        entries: Vec<(u16, Vec<u8>)>,
    },
}

fn any_key() -> impl Strategy<Value = Vec<u8>> {
    (1u8..=2, 0u32..3, 0u16..16).prop_map(|(namespace, session, n)| key(namespace, session, n))
}

fn any_value() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..40)
}

fn any_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        8 => (any_key(), any_value()).prop_map(|(key, value)| Op::Put { key, value }),
        3 => any_key().prop_map(|key| Op::Delete { key }),
        2 => any_key().prop_map(|key| Op::Get { key }),
        2 => (any_key(), any_key()).prop_map(|(a, b)| Op::Scan {
            start: a.clone().min(b.clone()),
            end: a.max(b),
        }),
        3 => Just(Op::Flush),
        1 => prop_oneof![
            Just(FlushStep::WriteSstable),
            Just(FlushStep::SaveManifest),
            Just(FlushStep::DeleteSegment),
        ]
        .prop_map(Op::CrashDuringFlush),
        2 => Just(Op::CompactOnce),
        1 => prop_oneof![
            Just(CompactStep::WriteOutputs),
            Just(CompactStep::SaveManifest),
            Just(CompactStep::Install),
        ]
        .prop_map(Op::CrashDuringCompaction),
        1 => Just(Op::CompactNow),
        1 => Just(Op::Reopen),
        1 => (1u8..=2, 0u32..3).prop_map(|(namespace, session)| Op::DropSession {
            namespace,
            session,
        }),
        1 => (
            1u8..=2,
            0u32..3,
            prop::collection::btree_map(0u16..16, any_value(), 1..10),
        )
            .prop_map(|(namespace, session, entries)| Op::Ingest {
                namespace,
                session,
                entries: entries.into_iter().collect(),
            }),
    ]
}

// small everything, so a few operations make several files and levels. the memtable never
// fills by itself: only Flush makes a file, and a put never waits for a flush thread there is
// none of
fn config() -> Config {
    let mut config: Config = Config {
        memtable: MemtableConfig {
            flush_threshold_bytes: 1 << 30,
            max_frozen: 1,
        },
        sstable: SstableConfig {
            block_size_bytes: 128,
            target_file_bytes: 200,
            ..SstableConfig::default()
        },
        ..Config::default()
    };
    // field by field: CompactionConfig grows (compaction.auto), this keeps compiling
    config.compaction.l0_trigger = 2;
    config.compaction.level1_bytes = 600;
    config.compaction.level_ratio = 2;
    config
}

struct Harness {
    dir: TempDir,
    store: Option<Store>,
    model: Model,
}

impl Harness {
    fn new() -> Harness {
        let dir: TempDir = TempDir::new().unwrap();
        let store: Store = Store::open_with(dir.path(), config(), false).unwrap();
        Harness {
            dir,
            store: Some(store),
            model: Model::new(),
        }
    }

    fn store(&self) -> &Store {
        self.store.as_ref().unwrap()
    }

    // a crash or a close: whatever is on disk is all the next open gets
    fn reopen(&mut self) {
        drop(self.store.take());
        self.store = Some(Store::open_with(self.dir.path(), config(), false).unwrap());
    }

    // swaps the active memtable out and flushes it up to last_step
    fn flush(&self, last_step: FlushStep) {
        let store: &Store = self.store();
        {
            let mut wal: MutexGuard<'_, WalState> = store.inner.wal.lock().unwrap();
            store.inner.swap(&mut wal).unwrap();
        }
        let frozen: Arc<Frozen> = store.inner.state.lock().unwrap().frozen[0].frozen.clone();
        if let Err(failure) = store.inner.run_flush(&frozen, last_step) {
            panic!("flush failed: {:?}", failure.error);
        }
    }

    fn apply(&mut self, op: &Op) {
        match op {
            Op::Put { key, value } => {
                self.store().put(key.clone(), value.clone()).unwrap();
                self.model.insert(key.clone(), value.clone());
            }
            Op::Delete { key } => {
                self.store().delete(key.clone()).unwrap();
                self.model.remove(key);
            }
            Op::Get { key } => {
                assert_eq!(self.store().get(key).unwrap().as_ref(), self.model.get(key));
            }
            Op::Scan { start, end } => {
                let found: Vec<(Vec<u8>, Vec<u8>)> = self
                    .store()
                    .scan(start, end)
                    .unwrap()
                    .into_iter()
                    .map(|kv| (kv.key, kv.value))
                    .collect();
                let expected: Vec<(Vec<u8>, Vec<u8>)> = self
                    .model
                    .range(start.clone()..end.clone())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                assert_eq!(found, expected, "scan {start:?}..{end:?}");
            }
            Op::Flush => self.flush(FlushStep::Install),
            Op::CrashDuringFlush(step) => {
                self.flush(*step);
                self.reopen();
            }
            Op::CompactOnce => {
                self.store().compact_once().unwrap();
            }
            Op::CrashDuringCompaction(step) => {
                self.store().compact_once_until(*step).unwrap();
                self.reopen();
            }
            Op::CompactNow => {
                self.store().compact_now().unwrap();
            }
            Op::Reopen => self.reopen(),
            Op::DropSession { namespace, session } => {
                let (start, end) = session_range(*namespace, *session);
                match self.store().drop_ranges(&[(start.clone(), end.clone())]) {
                    Ok(_) => {
                        let gone: Vec<Vec<u8>> = self
                            .model
                            .range(start..end)
                            .map(|(k, _)| k.clone())
                            .collect();
                        for key in gone {
                            self.model.remove(&key);
                        }
                    }
                    Err(StoreError::Drop(DropError::Unflushed | DropError::Straddles)) => {}
                    Err(error) => panic!("drop failed: {error:?}"),
                }
            }
            Op::Ingest {
                namespace,
                session,
                entries,
            } => {
                let mut ingest = self.store().begin_ingest().unwrap();
                for (n, value) in entries {
                    ingest
                        .put(key(*namespace, *session, *n), value.clone())
                        .unwrap();
                }
                match ingest.commit() {
                    Ok(_) => {
                        for (n, value) in entries {
                            self.model
                                .insert(key(*namespace, *session, *n), value.clone());
                        }
                    }
                    Err(StoreError::Ingest(IngestError::Overlaps)) => {}
                    Err(error) => panic!("ingest failed: {error:?}"),
                }
            }
        }
    }

    // every key the model has, with its value, and nothing else: by scan and by get
    fn check(&self, after: &Op) {
        let found: Vec<(Vec<u8>, Vec<u8>)> = self
            .store()
            .scan(&[0], &[0xFF])
            .unwrap()
            .into_iter()
            .map(|kv| (kv.key, kv.value))
            .collect();
        let expected: Vec<(Vec<u8>, Vec<u8>)> = self
            .model
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        assert_eq!(found, expected, "after {after:?}");
        for namespace in 1..=2 {
            for session in 0..3 {
                for n in 0..16 {
                    let key: Vec<u8> = key(namespace, session, n);
                    assert_eq!(
                        self.store().get(&key).unwrap().as_ref(),
                        self.model.get(&key),
                        "get {key:?} after {after:?}"
                    );
                }
            }
        }
    }
}

proptest! {
    #[test]
    fn the_store_always_holds_what_a_btreemap_would(ops in prop::collection::vec(any_op(), 1..60)) {
        let mut harness: Harness = Harness::new();
        for op in &ops {
            harness.apply(op);
            harness.check(op);
        }
        // and once more from disk alone
        harness.reopen();
        harness.check(&Op::Reopen);
        // nothing left behind: every file on disk is listed
        let store: &Store = harness.store();
        let listed: usize = store.sstable_count();
        let on_disk: usize = fs::read_dir(harness.dir.path())
            .unwrap()
            .filter(|entry| {
                let name: String = entry.as_ref().unwrap().file_name().to_string_lossy().into();
                name.ends_with(".sst")
            })
            .count();
        prop_assert_eq!(on_disk, listed);
    }
}
