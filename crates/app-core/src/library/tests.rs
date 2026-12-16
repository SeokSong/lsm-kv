// written by Claude: the app's lists and actions on a temporary store with the synthetic .ibt
// session (Spa, W13, driver 4242) and Verstappen's saved OpenF1 session 9135
use std::path::{Path, PathBuf};

use lsm_kv::config::Config;
use racedata::ibt::test_file::{START_DATE, full_session};
use racedata::openf1::import::import_openf1;
use tempfile::TempDir;

use super::*;

const DRIVER: u32 = 4242;
const W13: &str = "Mercedes-AMG W13 E Performance";
const W14: &str = "Mercedes-AMG W14 E Performance";

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    (dir, store)
}

// the synthetic session, started `days_later` days after START_DATE (another session id)
fn ibt_bytes(days_later: i64) -> Vec<u8> {
    let mut bytes: Vec<u8> = full_session(false, &[], 0..0);
    // the file's session start (unix seconds) is at byte 112: the import's session id
    let start: i64 = START_DATE + days_later * 86_400;
    bytes[112..120].copy_from_slice(&start.to_le_bytes());
    bytes
}

fn import(store: &Store, days_later: i64) -> u32 {
    import_bytes(store, ibt_bytes(days_later))
}

fn import_bytes(store: &Store, bytes: Vec<u8>) -> u32 {
    racedata::import::import_file(store, &IbtFile::parse(bytes).unwrap())
        .unwrap()
        .session_id
}

// the same session driven in another car: the name swapped for one as long, so no offset moves
fn in_w14(bytes: Vec<u8>) -> Vec<u8> {
    let (from, to): (&[u8], &[u8]) = (W13.as_bytes(), W14.as_bytes());
    let at: usize = bytes.windows(from.len()).position(|w| w == from).unwrap();
    let mut bytes: Vec<u8> = bytes;
    bytes[at..at + to.len()].copy_from_slice(to);
    bytes
}

fn openf1_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../racedata/testdata/openf1")
}

fn import_verstappen(store: &Store) {
    import_openf1(store, &openf1_root(), 9135, 1).unwrap();
}

fn sim(session: u32, lap: u16) -> LapKey {
    LapKey {
        source: Source::Sim,
        session,
        driver: DRIVER,
        lap,
    }
}

fn verstappen(lap: u16) -> LapKey {
    LapKey {
        source: Source::F1,
        session: 9135,
        driver: 1,
        lap,
    }
}

// ---------- home ----------

#[test]
fn an_empty_store_has_an_empty_home() {
    let (_dir, store) = new_store();
    assert!(home(&store).unwrap().is_empty());
}

#[test]
fn home_has_one_row_per_track_and_car() {
    let (_dir, store) = new_store();
    let first: u32 = import(&store, 0);
    let second: u32 = import(&store, 2);
    let rows: Vec<TrackCar> = home(&store).unwrap();
    assert_eq!(rows.len(), 1);
    let row: &TrackCar = &rows[0];
    assert_eq!(row.track_id, 523);
    assert_eq!(row.track_name, "Circuit de Spa-Francorchamps");
    assert_eq!(row.car, W13);
    assert_eq!(row.sessions, 2);
    // each synthetic session has 2 laps (one complete, one cut by the end of the file)
    let one: usize = read_session(&store, first, DRIVER).unwrap().laps.len();
    assert_eq!(row.laps, 2 * one);
    assert_eq!(row.last_driven, i64::from(second));
    assert!(row.driving_time_s > 0.0);
}

#[test]
fn home_is_newest_first() {
    let (_dir, store) = new_store();
    import(&store, 0);
    import_bytes(&store, in_w14(ibt_bytes(2)));
    import(&store, 4);
    let cars: Vec<String> = home(&store).unwrap().into_iter().map(|r| r.car).collect();
    assert_eq!(cars, vec![W13, W14]);
    let (_dir, store) = new_store();
    import(&store, 0);
    import_bytes(&store, in_w14(ibt_bytes(2)));
    let cars: Vec<String> = home(&store).unwrap().into_iter().map(|r| r.car).collect();
    assert_eq!(cars, vec![W14, W13]);
}

#[test]
fn f1_drivers_are_not_on_home() {
    let (_dir, store) = new_store();
    import_verstappen(&store);
    assert!(home(&store).unwrap().is_empty());
}

#[test]
fn the_outline_is_a_thumbnail_of_the_track() {
    let (_dir, store) = new_store();
    import(&store, 0);
    let outline: Vec<[f64; 2]> = home(&store).unwrap().remove(0).outline;
    assert!(
        outline.len() >= OUTLINE_POINTS && outline.len() <= OUTLINE_POINTS + 1,
        "{}",
        outline.len()
    );
    // meters from the lap's first point
    assert_eq!(outline[0], [0.0, 0.0]);
}

// ---------- sessions and laps ----------

#[test]
fn sessions_of_a_track_and_car_newest_first() {
    let (_dir, store) = new_store();
    let first: u32 = import(&store, 0);
    let second: u32 = import(&store, 2);
    let rows: Vec<SessionRow> = sessions(&store, 523, W13).unwrap();
    let ids: Vec<u32> = rows.iter().map(|r| r.session_id).collect();
    assert_eq!(ids, vec![second, first]);
    assert_eq!(rows[0].started, i64::from(second));
    assert_eq!(rows[0].driver_id, DRIVER);
    assert!(rows[0].fastest.is_some());
    assert!(
        sessions(&store, 523, "Ford Mustang GT3")
            .unwrap()
            .is_empty()
    );
    assert!(sessions(&store, 403, W13).unwrap().is_empty());
}

#[test]
fn the_fastest_lap_is_the_quickest_complete_lap() {
    let (_dir, store) = new_store();
    let id: u32 = import(&store, 0);
    let laps: Vec<LapRow> = sim_laps(&store, id, DRIVER).unwrap();
    let best: f64 = laps
        .iter()
        .filter(|l| l.complete && !l.pit_lap)
        .filter_map(|l| l.lap_time)
        .fold(f64::INFINITY, f64::min);
    assert_eq!(sessions(&store, 523, W13).unwrap()[0].fastest, Some(best));
}

fn lap(number: u16, complete: bool, pit_lap: bool, lap_time: Option<f64>) -> LapMeta {
    LapMeta {
        number,
        complete,
        pit_lap,
        lap_time,
        key_sector_times: None,
        iracing_split_times: None,
        start_time: None,
    }
}

#[test]
fn the_fastest_leaves_out_pit_and_unfinished_laps() {
    let laps: Vec<LapMeta> = vec![
        lap(0, false, true, Some(90.0)),
        lap(1, true, true, Some(100.0)),
        lap(2, true, false, Some(110.0)),
        lap(3, false, false, Some(105.0)),
        lap(4, true, false, Some(108.5)),
    ];
    assert_eq!(fastest(&laps), Some(108.5));
    assert_eq!(fastest(&laps[..2]), None);
    assert_eq!(driving_time(&laps), 513.5);
}

#[test]
fn a_sessions_laps_for_the_picker() {
    let (_dir, store) = new_store();
    let id: u32 = import(&store, 0);
    let laps: Vec<LapRow> = sim_laps(&store, id, DRIVER).unwrap();
    // iRacing counts the out lap as lap 0
    assert_eq!(laps[0].number, 0);
    assert!(laps.iter().any(|l| l.complete && l.lap_time.is_some()));
    assert!(matches!(
        sim_laps(&store, id + 1, DRIVER),
        Err(AppError { .. })
    ));
}

#[test]
fn an_f1_drivers_laps_for_the_picker() {
    let (_dir, store) = new_store();
    import_verstappen(&store);
    let laps: Vec<LapRow> = f1_laps(&store, 9135, 1).unwrap();
    let pole: &LapRow = laps.iter().find(|l| l.number == 21).unwrap();
    assert_eq!(pole.lap_time, Some(106.168));
    assert!(f1_laps(&store, 9135, 16).is_err());
}

// ---------- F1 in the store ----------

#[test]
fn spa_is_openf1_circuit_7() {
    assert_eq!(circuit_for_track(523), Some(7));
    assert_eq!(circuit_for_track(403), Some(19));
    // Daytona: not an F1 track
    assert_eq!(circuit_for_track(192), None);
}

#[test]
fn the_f1_drivers_in_the_store_by_circuit() {
    let (_dir, store) = new_store();
    import_verstappen(&store);
    let rows: Vec<F1Stored> = f1_stored(&store, Some(7)).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].full_name, "Max VERSTAPPEN");
    assert_eq!(rows[0].acronym, "VER");
    assert_eq!(rows[0].year, 2023);
    assert_eq!(rows[0].session_name, "Qualifying");
    assert_eq!(f1_stored(&store, None).unwrap(), rows);
    assert!(f1_stored(&store, Some(19)).unwrap().is_empty());
}

// ---------- compare ----------

#[test]
fn compare_my_lap_against_verstappens() {
    let (_dir, store) = new_store();
    let id: u32 = import(&store, 0);
    import_verstappen(&store);
    let result: Comparison = compare_laps(&store, &sim(id, 1), &verstappen(21)).unwrap();
    assert_eq!(result.comparison.label, "Max VERSTAPPEN, lap 21");
    assert_eq!(result.target.key, sim(id, 1));
    assert!(result.line_distance.is_some());
    // the app gets it as JSON
    let json: String = serde_json::to_string(&result).unwrap();
    assert!(json.contains("\"segments\""));
}

#[test]
fn two_of_my_own_laps_compare() {
    let (_dir, store) = new_store();
    let first: u32 = import(&store, 0);
    let second: u32 = import(&store, 2);
    assert!(compare_laps(&store, &sim(first, 1), &sim(second, 1)).is_ok());
}

#[test]
fn a_lap_against_itself_or_a_missing_lap_is_an_error_to_show() {
    let (_dir, store) = new_store();
    let id: u32 = import(&store, 0);
    assert_eq!(
        compare_laps(&store, &sim(id, 1), &sim(id, 1))
            .unwrap_err()
            .message,
        "pick two different laps"
    );
    assert_eq!(
        compare_laps(&store, &sim(id, 1), &verstappen(21))
            .unwrap_err()
            .message,
        "that F1 driver isn't in the database"
    );
    assert_eq!(
        compare_laps(&store, &sim(id, 1), &sim(id, 99))
            .unwrap_err()
            .message,
        "the session has no lap 99"
    );
}

// ---------- import and delete ----------

#[test]
fn an_ibt_file_imports_from_its_path() {
    let (dir, store) = new_store();
    let path: PathBuf = dir.path().join("w13_spa.ibt");
    std::fs::write(&path, ibt_bytes(0)).unwrap();
    let imported: Imported = import_ibt(&store, &path).unwrap();
    assert_eq!(imported.track_name, "Circuit de Spa-Francorchamps");
    assert_eq!(imported.car, W13);
    assert_eq!(imported.driver_id, DRIVER);
    let stored: usize = read_session(&store, imported.session_id, DRIVER)
        .unwrap()
        .laps
        .len();
    assert_eq!(imported.laps, stored);
    assert_eq!(home(&store).unwrap().len(), 1);
    // twice: refused, nothing changes
    assert_eq!(
        import_ibt(&store, &path).unwrap_err().message,
        "this session is already imported"
    );
    assert_eq!(home(&store).unwrap()[0].sessions, 1);
}

#[test]
fn a_file_that_isnt_an_ibt_is_an_error_to_show() {
    let (dir, store) = new_store();
    let path: PathBuf = dir.path().join("notes.ibt");
    std::fs::write(&path, b"not telemetry").unwrap();
    let error: AppError = import_ibt(&store, &path).unwrap_err();
    assert!(
        error.message.starts_with("not a readable .ibt file"),
        "{}",
        error.message
    );
    assert!(import_ibt(&store, &dir.path().join("missing.ibt")).is_err());
}

#[test]
fn deleting_a_session_takes_it_off_every_list() {
    let (_dir, store) = new_store();
    let first: u32 = import(&store, 0);
    let second: u32 = import(&store, 2);
    let deleted: Deleted = delete_sim(&store, first, DRIVER).unwrap();
    assert!(deleted.files > 0 && deleted.bytes > 0);
    let ids: Vec<u32> = sessions(&store, 523, W13)
        .unwrap()
        .iter()
        .map(|r| r.session_id)
        .collect();
    assert_eq!(ids, vec![second]);
    assert_eq!(home(&store).unwrap()[0].sessions, 1);
    assert_eq!(
        delete_sim(&store, first, DRIVER).unwrap_err().message,
        "that session isn't in the database"
    );
}
