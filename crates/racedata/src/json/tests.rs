// written by Claude from md-notes/f1-compare-decisions.md step 3: the code in json.rs has to pass
// these. sim: the synthetic session (ibt/test_file.rs, driver "Me: The Driver", lap 1 complete).
// F1: the saved OpenF1 session (Verstappen, Spa 2023 qualifying, lap 21 = pole)
use super::*;
use crate::ibt::IbtFile;
use crate::ibt::test_file::{START_DATE, full_session};
use crate::import::import_file;
use crate::openf1::import::import_openf1;
use crate::read::{list_f1, list_sessions, read_f1_lap, read_lap};
use lsm_kv::config::Config;
use lsm_kv::store::Store;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SESSION: u32 = START_DATE as u32;
const DRIVER: u32 = 4242;

// every key a lap file has, sim or F1
const KEYS: [&str; 13] = [
    "channels",
    "format",
    "key_sector_lines",
    "label",
    "lap",
    "meta",
    "position",
    "position_time",
    "source",
    "start_time",
    "time",
    "track_length_m",
    "track_name",
];

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    (dir, store)
}

// the synthetic session's metadata and its lap 1
fn sim_lap() -> (SessionMeta, LapData) {
    let (_dir, store) = new_store();
    import_file(
        &store,
        &IbtFile::parse(full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
    let session: SessionMeta = list_sessions(&store).unwrap().remove(0);
    let data: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    (session, data)
}

// Verstappen's entry and his pole lap
fn f1_lap() -> (F1Entry, LapData) {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    let (_dir, store) = new_store();
    import_openf1(&store, &root, 9135, 1).unwrap();
    let entry: F1Entry = list_f1(&store).unwrap().remove(0);
    let data: LapData = read_f1_lap(&store, 9135, 1, 21).unwrap();
    (entry, data)
}

fn keys(value: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(|key| key.as_str())
        .collect();
    keys.sort();
    keys
}

fn floats(value: &Value) -> Vec<f64> {
    value
        .as_array()
        .unwrap_or_else(|| panic!("not an array: {value}"))
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect()
}

// ---------- the header ----------

#[test]
fn the_sim_header() {
    let (session, _data) = sim_lap();
    let header: Header = Header::sim(&session, 1);
    assert_eq!(header.source, "iracing");
    assert_eq!(header.label, "Me: The Driver, lap 1");
    assert_eq!(header.track_name, "Circuit de Spa-Francorchamps");
    // iRacing's own length, not the real track's
    assert!((header.track_length_m - 6929.3).abs() < 1e-6);
    assert_eq!(header.key_sector_lines, session.key_sector_lines);
}

#[test]
fn the_f1_header() {
    let (entry, _data) = f1_lap();
    let header: Header = Header::f1(&entry, 21);
    assert_eq!(header.source, "openf1");
    assert_eq!(header.label, "Max VERSTAPPEN, lap 21");
    assert_eq!(
        header.track_name,
        "Circuit de Spa-Francorchamps, Grand Prix"
    );
    // the track table's length
    assert_eq!(header.track_length_m, 7004.0);
    assert_eq!(header.key_sector_lines, entry.session.key_sector_lines);
}

#[test]
fn the_label_has_the_lap_asked_for() {
    let (session, _data) = sim_lap();
    assert_eq!(Header::sim(&session, 7).label, "Me: The Driver, lap 7");
    let (entry, _data) = f1_lap();
    assert_eq!(Header::f1(&entry, 13).label, "Max VERSTAPPEN, lap 13");
}

// ---------- the file ----------

#[test]
fn a_file_is_labelled_with_its_own_lap() {
    // lap 2 of the synthetic session never ends: it still reads back and gets its own label
    let (_dir, store) = new_store();
    import_file(
        &store,
        &IbtFile::parse(full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
    let session: SessionMeta = list_sessions(&store).unwrap().remove(0);
    let data: LapData = read_lap(&store, SESSION, DRIVER, 2).unwrap();
    assert_eq!(
        sim_json(&session, &data)["label"],
        json!("Me: The Driver, lap 2")
    );

    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    import_openf1(&store, &root, 9135, 1).unwrap();
    let entry: F1Entry = list_f1(&store).unwrap().remove(0);
    let data: LapData = read_f1_lap(&store, 9135, 1, 13).unwrap();
    assert_eq!(
        f1_json(&entry, &data)["label"],
        json!("Max VERSTAPPEN, lap 13")
    );
}

#[test]
fn sim_and_f1_files_have_the_same_keys() {
    let (session, data) = sim_lap();
    assert_eq!(keys(&sim_json(&session, &data)), KEYS);
    let (entry, data) = f1_lap();
    assert_eq!(keys(&f1_json(&entry, &data)), KEYS);
}

#[test]
fn the_header_is_in_the_file() {
    let (entry, data) = f1_lap();
    let file: Value = f1_json(&entry, &data);
    assert_eq!(file["format"], json!(FORMAT));
    assert_eq!(file["format"], json!(1));
    assert_eq!(file["source"], json!("openf1"));
    assert_eq!(file["label"], json!("Max VERSTAPPEN, lap 21"));
    assert_eq!(
        file["track_name"],
        json!("Circuit de Spa-Francorchamps, Grand Prix")
    );
    assert_eq!(file["track_length_m"], json!(7004.0));
    assert_eq!(
        floats(&file["key_sector_lines"]),
        entry.session.key_sector_lines
    );

    let (session, data) = sim_lap();
    let file: Value = sim_json(&session, &data);
    assert_eq!(file["source"], json!("iracing"));
    assert_eq!(file["label"], json!("Me: The Driver, lap 1"));
    assert_eq!(file["track_length_m"], json!(session.track_length_m));
}

#[test]
fn the_lap_is_its_metadata() {
    let (entry, data) = f1_lap();
    let file: Value = f1_json(&entry, &data);
    assert_eq!(file["lap"]["number"], json!(21));
    assert_eq!(file["lap"]["complete"], json!(true));
    assert_eq!(file["lap"]["lap_time"], json!(106.168));
    assert_eq!(file["lap"], json!(data.lap));
}

#[test]
fn the_arrays_are_the_lap_data() {
    let (session, data) = sim_lap();
    let file: Value = sim_json(&session, &data);
    assert_eq!(file["start_time"], json!(data.start_time));
    assert_eq!(floats(&file["time"]), data.time);
    assert_eq!(floats(&file["position_time"]), data.position_time);
    for series in &data.channels {
        assert_eq!(
            floats(&file["channels"][&series.name]),
            series.values,
            "{}",
            series.name
        );
    }
    for series in &data.position {
        assert_eq!(
            floats(&file["position"][&series.name]),
            series.values,
            "{}",
            series.name
        );
    }
    // nothing more than the lap has
    assert_eq!(
        file["channels"].as_object().unwrap().len(),
        data.channels.len()
    );
    assert_eq!(
        file["position"].as_object().unwrap().len(),
        data.position.len()
    );
}

#[test]
fn f1_position_keeps_its_own_times() {
    // OpenF1 samples position at other moments than the car data
    let (entry, data) = f1_lap();
    let file: Value = f1_json(&entry, &data);
    assert_eq!(floats(&file["time"]), data.time);
    assert_eq!(floats(&file["position_time"]), data.position_time);
    assert_ne!(data.time.len(), data.position_time.len());
    assert_eq!(
        floats(&file["position"]["x"]).len(),
        data.position_time.len()
    );
    assert_eq!(floats(&file["channels"]["speed"]).len(), data.time.len());
    // only what OpenF1 has
    assert!(file["channels"].get("steering").is_none());
}

#[test]
fn the_sim_meta_is_the_session_metadata() {
    let (session, data) = sim_lap();
    let file: Value = sim_json(&session, &data);
    assert_eq!(file["meta"], json!(session));
    assert_eq!(file["meta"]["session_id"], json!(SESSION));
    assert_eq!(file["meta"]["car"], json!("Mercedes-AMG W13 E Performance"));
}

#[test]
fn the_f1_meta_is_the_session_and_the_driver() {
    let (entry, data) = f1_lap();
    let file: Value = f1_json(&entry, &data);
    assert_eq!(keys(&file["meta"]), vec!["driver", "session"]);
    assert_eq!(file["meta"]["session"], json!(entry.session));
    assert_eq!(file["meta"]["driver"], json!(entry.driver));
    assert_eq!(
        file["meta"]["driver"]["team_name"],
        json!("Red Bull Racing")
    );
}

// ---------- file names ----------

#[test]
fn file_names() {
    assert_eq!(sim_file_name(1794869519, 2), "sim-1794869519-lap2.json");
    assert_eq!(f1_file_name(9135, 1, 21), "f1-9135-1-lap21.json");
    assert_eq!(f1_file_name(9135, 16, 3), "f1-9135-16-lap3.json");
}
