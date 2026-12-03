// written by Claude from md/OPENF1.md: the code in import.rs has to pass these. the saved session:
// Verstappen, Spa 2023 qualifying, laps 12 (pit out), 13, 21 (pole)
use super::*;
use crate::chunk::Chunk;
use crate::keys::{F1_DRIVER, F1_SESSION, f1_lap_range};
use lsm_kv::config::Config;
use lsm_kv::store::KeyValue;
use std::path::PathBuf;
use tempfile::TempDir;

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1")
}

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    (dir, store)
}

fn everything(store: &Store) -> Vec<KeyValue> {
    store.scan(&[0x00], &[0xFF]).unwrap()
}

fn import(store: &Store, cut: SectorCut) -> F1ImportSummary {
    import_openf1(store, &testdata(), 9135, 1, cut).unwrap()
}

// the saved cache copied to a temp dir, so a test can change it
fn cache_copy() -> (TempDir, PathBuf) {
    let dir: TempDir = TempDir::new().unwrap();
    let root: PathBuf = dir.path().join("openf1");
    copy_dir(&testdata(), &root);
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

// rows of every chunk in [start, end), decoded
fn rows_in(store: &Store, start: &[u8], end: &[u8]) -> usize {
    store
        .scan(start, end)
        .unwrap()
        .iter()
        .map(|entry| Chunk::decode(&entry.value).unwrap().row_count())
        .sum()
}

// (sector, chunk) of every key in [start, end)
fn sectors_in(store: &Store, start: &[u8], end: &[u8]) -> Vec<(u8, u16)> {
    store
        .scan(start, end)
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry.key[9],
                u16::from_be_bytes([entry.key[10], entry.key[11]]),
            )
        })
        .collect()
}

// ---------- an import ----------

#[test]
fn the_summary() {
    let (_dir, store) = new_store();
    let summary: F1ImportSummary = import(&store, SectorCut::Official);
    assert_eq!(summary.session_key, 9135);
    assert_eq!(summary.driver_number, 1);
    assert_eq!(summary.laps, 3);
    assert_eq!(summary.complete_laps, 2); // 13 and 21. 12 is a pit out lap
    assert!(summary.wrote_session);
    // every chunk key, the session value, the driver value
    assert_eq!(summary.chunks + 2, everything(&store).len());
    assert!(summary.bytes > 0);
}

#[test]
fn keys_are_telemetry_then_position_then_session_then_driver() {
    let (_dir, store) = new_store();
    import(&store, SectorCut::Official);
    let namespaces: Vec<u8> = everything(&store)
        .iter()
        .map(|entry| entry.key[0])
        .collect();
    let count = |namespace: u8| namespaces.iter().filter(|n| **n == namespace).count();
    // 3 laps x 3 sectors, one chunk each, in both streams
    assert_eq!(count(F1_TELEMETRY), 9);
    assert_eq!(count(F1_POSITION), 9);
    assert_eq!(count(F1_SESSION), 1);
    assert_eq!(count(F1_DRIVER), 1);
}

#[test]
fn a_lap_is_three_sectors_of_one_chunk() {
    let (_dir, store) = new_store();
    import(&store, SectorCut::Lines);
    for namespace in [F1_TELEMETRY, F1_POSITION] {
        let (start, end) = f1_lap_range(namespace, 9135, 1, 21);
        assert_eq!(
            sectors_in(&store, &start, &end),
            vec![(1, 0), (2, 0), (3, 0)]
        );
    }
}

#[test]
fn every_sample_of_a_lap_is_stored_once() {
    let session: CachedSession = CachedSession::load(&testdata(), 9135, 1).unwrap();
    for cut in [SectorCut::Lines, SectorCut::Official] {
        let (_dir, store) = new_store();
        import(&store, cut);
        for lap in split_laps(&session) {
            let (start, end) = f1_lap_range(F1_TELEMETRY, 9135, 1, lap.number);
            assert_eq!(
                rows_in(&store, &start, &end),
                lap.car_rows.len(),
                "{cut:?} lap {}",
                lap.number
            );
            let (start, end) = f1_lap_range(F1_POSITION, 9135, 1, lap.number);
            assert_eq!(
                rows_in(&store, &start, &end),
                lap.location_rows.len(),
                "{cut:?} lap {}",
                lap.number
            );
        }
    }
}

#[test]
fn the_metadata_is_stored() {
    let (_dir, store) = new_store();
    import(&store, SectorCut::Lines);
    let session: F1SessionMeta =
        F1SessionMeta::decode(&store.get(&f1_session_key(9135)).unwrap().unwrap()).unwrap();
    assert_eq!(
        session.track_name,
        "Circuit de Spa-Francorchamps, Grand Prix"
    );
    assert_eq!(session.lap_length_m, 7004.0);
    let driver: F1DriverMeta =
        F1DriverMeta::decode(&store.get(&f1_driver_key(9135, 1)).unwrap().unwrap()).unwrap();
    assert_eq!(driver.full_name, "Max VERSTAPPEN");
    assert_eq!(driver.sector_cut, "lines");
    let laps: Vec<u16> = driver.laps.iter().map(|lap| lap.number).collect();
    assert_eq!(laps, vec![12, 13, 21]);
}

#[test]
fn the_two_cuts_split_the_pole_lap_almost_the_same_and_the_pit_out_lap_differently() {
    // what decision 8 wants to see on real data: on a flying lap the cuts agree to a sample or
    // two per boundary. on the pit out lap the lap fraction drifts, so the lines land elsewhere
    let (_a, lines) = new_store();
    let (_b, official) = new_store();
    import(&lines, SectorCut::Lines);
    import(&official, SectorCut::Official);
    let per_sector = |store: &Store, lap: u16| -> Vec<usize> {
        (1..=3u8)
            .map(|sector| {
                let start: Vec<u8> = f1_chunk_key(F1_TELEMETRY, 9135, 1, lap, sector, 0);
                let end: Vec<u8> = f1_chunk_key(F1_TELEMETRY, 9135, 1, lap, sector + 1, 0);
                rows_in(store, &start, &end)
            })
            .collect()
    };
    let (pole_lines, pole_official) = (per_sector(&lines, 21), per_sector(&official, 21));
    for (a, b) in pole_lines.iter().zip(&pole_official) {
        assert!(
            a.abs_diff(*b) <= 2,
            "lap 21: lines {pole_lines:?}, official {pole_official:?}"
        );
    }
    let (pit_lines, pit_official) = (per_sector(&lines, 12), per_sector(&official, 12));
    assert_ne!(pit_lines, pit_official, "lap 12");
}

// ---------- a second driver, the same driver twice ----------

#[test]
fn a_second_driver_of_the_session_imports_next_to_the_first() {
    // driver 16 is in drivers.json: give him a copy of driver 1's samples
    let (_cache, root) = cache_copy();
    copy_dir(&root.join("9135").join("1"), &root.join("9135").join("16"));
    let (_dir, store) = new_store();
    import_openf1(&store, &root, 9135, 1, SectorCut::Official).unwrap();
    let second: F1ImportSummary = import_openf1(&store, &root, 9135, 16, SectorCut::Lines).unwrap();

    // 0x03 was already there: not written again (that would be an overlap)
    assert!(!second.wrote_session);
    let all: Vec<KeyValue> = everything(&store);
    assert_eq!(
        all.iter()
            .filter(|entry| entry.key[0] == F1_SESSION)
            .count(),
        1
    );
    assert_eq!(
        all.iter().filter(|entry| entry.key[0] == F1_DRIVER).count(),
        2
    );
    let sixteen: F1DriverMeta =
        F1DriverMeta::decode(&store.get(&f1_driver_key(9135, 16)).unwrap().unwrap()).unwrap();
    assert_eq!(sixteen.driver_number, 16);
    assert_eq!(sixteen.sector_cut, "lines");
    let (start, end) = f1_lap_range(F1_TELEMETRY, 9135, 16, 21);
    assert!(rows_in(&store, &start, &end) > 0);
}

#[test]
fn the_same_driver_twice_is_already_imported_and_changes_nothing() {
    let (_dir, store) = new_store();
    import(&store, SectorCut::Official);
    let before: Vec<KeyValue> = everything(&store);
    let again = import_openf1(&store, &testdata(), 9135, 1, SectorCut::Lines);
    assert!(
        matches!(again, Err(F1ImportError::AlreadyImported)),
        "{again:?}"
    );
    assert_eq!(everything(&store), before);
}

// ---------- refusals ----------

#[test]
fn a_circuit_not_in_the_track_table_is_refused() {
    // the lines and the lap length come from the table: no guessing
    let (_cache, root) = cache_copy();
    let path: PathBuf = root.join("9135").join("session.json");
    let text: String = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\"circuit_key\": 7", "\"circuit_key\": 999");
    std::fs::write(&path, text).unwrap();
    let (_dir, store) = new_store();
    let result = import_openf1(&store, &root, 9135, 1, SectorCut::Official);
    assert!(
        matches!(result, Err(F1ImportError::UnknownCircuit(999))),
        "{result:?}"
    );
    assert!(everything(&store).is_empty());
}

#[test]
fn a_driver_without_laps_is_no_laps() {
    let (_cache, root) = cache_copy();
    std::fs::write(root.join("9135").join("1").join("laps.json"), "[]").unwrap();
    let (_dir, store) = new_store();
    let result = import_openf1(&store, &root, 9135, 1, SectorCut::Official);
    assert!(matches!(result, Err(F1ImportError::NoLaps)), "{result:?}");
    assert!(everything(&store).is_empty());
}

#[test]
fn a_session_not_fetched_is_an_openf1_error() {
    let (_dir, store) = new_store();
    let result = import_openf1(&store, &testdata(), 1234, 1, SectorCut::Official);
    assert!(
        matches!(result, Err(F1ImportError::OpenF1(OpenF1Error::Io { .. }))),
        "{result:?}"
    );
    assert!(everything(&store).is_empty());
}

#[test]
fn f1_and_sim_data_live_side_by_side() {
    // an F1 import next to a sim import: different namespaces, nothing in the way
    let (_dir, store) = new_store();
    crate::import::import_file(
        &store,
        &crate::ibt::IbtFile::parse(crate::ibt::test_file::full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
    let sim_keys: usize = everything(&store).len();
    let summary: F1ImportSummary = import(&store, SectorCut::Official);
    assert_eq!(everything(&store).len(), sim_keys + summary.chunks + 2);
}
