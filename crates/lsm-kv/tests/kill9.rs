// kill -9 crash tests. a child process puts and deletes as fast as it can, compacting every so
// often, and prints each operation's number once it returned Ok (acked). the parent kills it
// with SIGKILL at some point (no destructors, no close, buffers lost) and opens the store:
//
// - every acked operation is there: each key holds the value of its last acked write
// - nothing past the one operation that may have been in flight when the kill came
// - the store takes writes again
//
// the child is this test binary run again with LSM_KV_KILL9_DIR set, see writer_child.
// unix only: SIGKILL. scripts/repeat-tests.sh 20 kill runs it many times
#![cfg(unix)]

use std::collections::BTreeMap;
use std::env;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use lsm_kv::config::Config;
use lsm_kv::store::Store;
use tempfile::TempDir;

const DIR_VAR: &str = "LSM_KV_KILL9_DIR";
// the child overwrites these keys again and again, so a crash can land on any version
const KEYS: u64 = 200;
// every 64th operation the child compacts too, so a kill can land mid-compaction
const COMPACT_EVERY: u64 = 64;
// kill once the parent has read this many acks. the child is a little ahead by then, and
// fsync timing moves it around more
const KILL_AFTER: [u64; 8] = [1, 40, 130, 300, 610, 900, 1_400, 2_000];

// operation i: a delete on every 7th, a put otherwise. key i % KEYS
fn key(i: u64) -> Vec<u8> {
    let mut key: Vec<u8> = vec![0x01];
    key.extend_from_slice(&(i % KEYS).to_be_bytes());
    key
}

fn value(i: u64) -> Option<Vec<u8>> {
    if i.is_multiple_of(7) {
        return None;
    }
    let mut value: Vec<u8> = i.to_be_bytes().to_vec();
    value.resize(60, (i % 251) as u8);
    Some(value)
}

// a 4 KiB memtable: a flush about every 50 operations, and L0 fills fast
fn config() -> Config {
    let mut config: Config = Config::default();
    config.memtable.flush_threshold_bytes = 4 * 1024;
    config.compaction.l0_trigger = 2;
    config.compaction.level1_bytes = 16 * 1024;
    config.compaction.level_ratio = 2;
    config.sstable.target_file_bytes = 2 * 1024;
    config
}

// runs only as the child. as a plain test (no DIR_VAR) it passes right away
#[test]
fn writer_child() {
    let Ok(dir) = env::var(DIR_VAR) else {
        return;
    };
    let store: Store = Store::open(Path::new(&dir), config()).unwrap();
    let mut out = std::io::stdout().lock();
    // until killed
    let mut i: u64 = 0;
    loop {
        i += 1;
        match value(i) {
            Some(value) => store.put(key(i), value).unwrap(),
            None => store.delete(key(i)).unwrap(),
        }
        writeln!(out, "acked {i}").unwrap();
        out.flush().unwrap();
        if i.is_multiple_of(COMPACT_EVERY) {
            store.compact_once().unwrap();
        }
    }
}

fn spawn_writer(dir: &Path) -> Child {
    Command::new(env::current_exe().unwrap())
        .args(["--exact", "writer_child", "--nocapture", "--test-threads=1"])
        .env(DIR_VAR, dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

// the newest acked operation, after killing the child once it acked kill_after
fn run_and_kill(dir: &Path, kill_after: u64) -> u64 {
    let mut child: Child = spawn_writer(dir);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut acked: u64 = 0;
    let mut killed: bool = false;
    // after the kill, the lines already in the pipe were acked too
    while let Some(Ok(line)) = lines.next() {
        if let Some(n) = line.strip_prefix("acked ") {
            acked = n.parse().unwrap();
        }
        if acked >= kill_after && !killed {
            child.kill().unwrap();
            killed = true;
        }
    }
    let status = child.wait().unwrap();
    assert!(
        killed,
        "the writer stopped by itself after {acked} acks ({status}): {}",
        std::io::read_to_string(child.stderr.take().unwrap()).unwrap()
    );
    acked
}

// key -> its value after operations 1..=last (None: deleted or never written)
fn expected(last: u64) -> BTreeMap<Vec<u8>, Option<Vec<u8>>> {
    let mut keys: BTreeMap<Vec<u8>, Option<Vec<u8>>> = BTreeMap::new();
    for i in 1..=last {
        keys.insert(key(i), value(i));
    }
    keys
}

#[test]
fn every_acked_write_survives_kill_9() {
    for kill_after in KILL_AFTER {
        let dir: TempDir = TempDir::new().unwrap();
        let acked: u64 = run_and_kill(dir.path(), kill_after);

        let store: Store = Store::open(dir.path(), config()).unwrap();
        // operation acked + 1 may or may not have made it, nothing after it can have started
        let without: BTreeMap<Vec<u8>, Option<Vec<u8>>> = expected(acked);
        let with: BTreeMap<Vec<u8>, Option<Vec<u8>>> = expected(acked + 1);
        for i in 0..KEYS {
            let key: Vec<u8> = key(i);
            let found: Option<Vec<u8>> = store.get(&key).unwrap();
            let before: Option<Vec<u8>> = without.get(&key).cloned().flatten();
            let after: Option<Vec<u8>> = with.get(&key).cloned().flatten();
            assert!(
                found == before || found == after,
                "killed after {acked} acks: key {i} holds {found:?}, expected {before:?}"
            );
        }
        // the scan agrees with the gets: no key outside the ones written
        for kv in store.scan(&[0x00], &[0xFF]).unwrap() {
            assert_eq!(kv.key.len(), 9, "unexpected key {:?}", kv.key);
        }
        // and the store takes writes again
        store.put(key(1), b"after".to_vec()).unwrap();
        assert_eq!(store.get(&key(1)).unwrap(), Some(b"after".to_vec()));
    }
}
