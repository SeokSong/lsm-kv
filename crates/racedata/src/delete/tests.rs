// written by Claude from md-notes/delete-session-decisions.md: the code in delete.rs has to pass
// these. sim: the synthetic session (ibt/test_file.rs, session START_DATE, driver 4242). F1: the
// saved OpenF1 session 9135 (Verstappen), and a copy of him as driver 16
use super::*;
use crate::ibt::IbtFile;
use crate::ibt::test_file::{START_DATE, full_session};
use crate::import::import_file;
use crate::openf1::import::import_openf1;
use crate::read::{ReadError, list_f1, list_sessions, read_f1_lap, read_lap};
use lsm_kv::config::Config;
use lsm_kv::store::{DropError, KeyValue};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SESSION: u32 = START_DATE as u32;
const DRIVER: u32 = 4242;

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    (dir, store)
}

fn import_sim(store: &Store) {
    import_file(
        store,
        &IbtFile::parse(full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
}

// the saved cache copied to a temp dir with driver 16 added (a copy of driver 1's samples)
fn f1_cache() -> (TempDir, PathBuf) {
    let testdata: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    let dir: TempDir = TempDir::new().unwrap();
    let root: PathBuf = dir.path().join("openf1");
    copy_dir(&testdata, &root);
    copy_dir(&root.join("9135").join("1"), &root.join("9135").join("16"));
    (dir, root)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target: PathBuf = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

// two drivers of session 9135
fn import_f1(store: &Store, root: &Path) {
    import_openf1(store, root, 9135, 1).unwrap();
    import_openf1(store, root, 9135, 16).unwrap();
}

fn everything(store: &Store) -> Vec<KeyValue> {
    store.scan(&[0x00], &[0xFF]).unwrap()
}

// ---------- the ranges ----------

#[test]
fn a_prefix_range_ends_at_the_next_prefix() {
    assert_eq!(
        prefix_range(&[0x05, 0x00, 0x00, 0x00, 0x07]),
        (
            vec![0x05, 0x00, 0x00, 0x00, 0x07],
            vec![0x05, 0x00, 0x00, 0x00, 0x08]
        )
    );
}

#[test]
fn a_prefix_range_carries_past_ff() {
    assert_eq!(
        prefix_range(&[0x05, 0x00, 0x00, 0x00, 0xFF]).1,
        vec![0x05, 0x00, 0x00, 0x01, 0x00]
    );
    assert_eq!(
        prefix_range(&[0x05, 0x00, 0xFF, 0xFF, 0xFF]).1,
        vec![0x05, 0x01, 0x00, 0x00, 0x00]
    );
}

#[test]
fn a_prefix_range_holds_every_key_with_the_prefix_and_nothing_else() {
    let (start, end) = prefix_range(&[0x05, 0x00, 0x00, 0x00, 0xFF]);
    let inside = |key: &[u8]| start.as_slice() <= key && key < end.as_slice();
    assert!(inside(&[0x05, 0x00, 0x00, 0x00, 0xFF]));
    assert!(inside(&[0x05, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]));
    assert!(!inside(&[0x05, 0x00, 0x00, 0x00, 0xFE, 0xFF]));
    assert!(!inside(&[0x05, 0x00, 0x00, 0x01, 0x00]));
}

#[test]
fn a_sim_session_is_three_ranges() {
    let ranges: Vec<(Vec<u8>, Vec<u8>)> = sim_session_ranges(0x0102_0304, 0x0A0B_0C0D);
    let prefix = |namespace: u8| vec![namespace, 0x01, 0x02, 0x03, 0x04, 0x0A, 0x0B, 0x0C, 0x0D];
    let end = |namespace: u8| vec![namespace, 0x01, 0x02, 0x03, 0x04, 0x0A, 0x0B, 0x0C, 0x0E];
    assert_eq!(
        ranges,
        vec![
            (prefix(0x05), end(0x05)),
            (prefix(0x06), end(0x06)),
            (prefix(0x07), end(0x07)),
        ]
    );
}

#[test]
fn an_f1_session_is_four_ranges() {
    let ranges: Vec<(Vec<u8>, Vec<u8>)> = f1_session_ranges(9135);
    let mut expected: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for namespace in [0x01, 0x02, 0x03, 0x04] {
        let mut start: Vec<u8> = vec![namespace];
        start.extend_from_slice(&9135u32.to_be_bytes());
        let mut end: Vec<u8> = vec![namespace];
        end.extend_from_slice(&9136u32.to_be_bytes());
        expected.push((start, end));
    }
    assert_eq!(ranges, expected);
}

// ---------- sim ----------

#[test]
fn deleting_a_sim_session_removes_everything_it_wrote() {
    let (_dir, store) = new_store();
    import_sim(&store);
    let info: DropInfo = delete_sim_session(&store, SESSION, DRIVER).unwrap();
    // at least one file per namespace: telemetry, position, metadata
    assert!(info.files >= 3, "{info:?}");
    assert!(info.bytes > 0);
    assert!(everything(&store).is_empty());
    assert_eq!(store.sstable_count(), 0);
    assert!(list_sessions(&store).unwrap().is_empty());
    assert!(matches!(
        read_lap(&store, SESSION, DRIVER, 1),
        Err(ReadError::SessionNotFound)
    ));
}

#[test]
fn deleting_a_sim_session_leaves_f1_alone() {
    let (_dir, store) = new_store();
    let (_cache, root) = f1_cache();
    import_sim(&store);
    import_f1(&store, &root);
    let f1_keys: Vec<KeyValue> = everything(&store)
        .into_iter()
        .filter(|kv| kv.key[0] <= 0x04)
        .collect();

    delete_sim_session(&store, SESSION, DRIVER).unwrap();
    assert_eq!(everything(&store), f1_keys);
    assert_eq!(list_f1(&store).unwrap().len(), 2);
}

#[test]
fn a_sim_session_can_be_imported_again_after_a_delete() {
    let (_dir, store) = new_store();
    import_sim(&store);
    let before: Vec<KeyValue> = everything(&store);
    delete_sim_session(&store, SESSION, DRIVER).unwrap();
    import_sim(&store);
    assert_eq!(everything(&store), before);
}

#[test]
fn an_unknown_sim_session_is_not_found() {
    let (_dir, store) = new_store();
    import_sim(&store);
    let before: Vec<KeyValue> = everything(&store);
    // another session, and the right session with another driver
    for (session, driver) in [(SESSION + 1, DRIVER), (SESSION, DRIVER + 1)] {
        let result = delete_sim_session(&store, session, driver);
        assert!(matches!(result, Err(DeleteError::NotFound)), "{result:?}");
    }
    assert_eq!(everything(&store), before);
}

// ---------- F1 ----------

#[test]
fn deleting_an_f1_session_removes_every_driver_and_the_session() {
    let (_dir, store) = new_store();
    let (_cache, root) = f1_cache();
    import_f1(&store, &root);
    assert_eq!(list_f1(&store).unwrap().len(), 2);

    let info: DropInfo = delete_f1_session(&store, 9135).unwrap();
    // two drivers x (telemetry, position, driver) + the session
    assert!(info.files >= 7, "{info:?}");
    assert!(everything(&store).is_empty());
    assert_eq!(store.sstable_count(), 0);
    assert!(list_f1(&store).unwrap().is_empty());
    for driver in [1, 16] {
        assert!(matches!(
            read_f1_lap(&store, 9135, driver, 21),
            Err(ReadError::SessionNotFound)
        ));
    }
}

#[test]
fn deleting_an_f1_session_leaves_sim_alone() {
    let (_dir, store) = new_store();
    let (_cache, root) = f1_cache();
    import_sim(&store);
    import_f1(&store, &root);
    let sim_keys: Vec<KeyValue> = everything(&store)
        .into_iter()
        .filter(|kv| kv.key[0] >= 0x05)
        .collect();

    delete_f1_session(&store, 9135).unwrap();
    assert_eq!(everything(&store), sim_keys);
    assert_eq!(list_sessions(&store).unwrap().len(), 1);
    read_lap(&store, SESSION, DRIVER, 1).unwrap();
}

#[test]
fn an_f1_session_can_be_imported_again_after_a_delete() {
    // the session value (0x03) is gone too, so the first driver writes it again
    let (_dir, store) = new_store();
    let (_cache, root) = f1_cache();
    import_f1(&store, &root);
    let before: Vec<KeyValue> = everything(&store);
    delete_f1_session(&store, 9135).unwrap();
    let again = import_openf1(&store, &root, 9135, 1).unwrap();
    assert!(again.wrote_session);
    import_openf1(&store, &root, 9135, 16).unwrap();
    assert_eq!(everything(&store), before);
}

#[test]
fn an_unknown_f1_session_is_not_found() {
    let (_dir, store) = new_store();
    let (_cache, root) = f1_cache();
    import_f1(&store, &root);
    let before: Vec<KeyValue> = everything(&store);
    let result = delete_f1_session(&store, 9141);
    assert!(matches!(result, Err(DeleteError::NotFound)), "{result:?}");
    assert_eq!(everything(&store), before);
}

#[test]
fn a_store_refusal_comes_back_as_a_store_error() {
    // a put still in the memtable inside the session's ranges: the store refuses the drop
    let (_dir, store) = new_store();
    import_sim(&store);
    let mut stray: Vec<u8> = vec![0x05];
    stray.extend_from_slice(&SESSION.to_be_bytes());
    stray.extend_from_slice(&DRIVER.to_be_bytes());
    stray.extend_from_slice(&[0xFF; 5]);
    store.put(stray, vec![1]).unwrap();
    let result = delete_sim_session(&store, SESSION, DRIVER);
    assert!(
        matches!(
            result,
            Err(DeleteError::Store(StoreError::Drop(DropError::Unflushed)))
        ),
        "{result:?}"
    );
    assert_eq!(list_sessions(&store).unwrap().len(), 1);
}
