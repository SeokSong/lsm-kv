// written by Claude from md-notes/lap-compare-decisions.md: the code in read.rs has to pass these.
// every test imports the synthetic session (ibt/test_file.rs full_session) and reads it back:
// 30 s laps at 60 Hz, lap 0 starts mid-lap, lap 1 is complete (starts at 12.995 s,
// its first row 0.005 s later), lap 2 never ends
use super::*;
use crate::chunk::{Column, RPM};
use crate::ibt::test_file::{START_DATE, full_session};
use crate::ibt::{IbtFile, Lap, LapChannels, split_laps};
use crate::import::{import_file, import_ibt};
use lsm_kv::config::Config;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const SESSION: u32 = START_DATE as u32;
const DRIVER: u32 = 4242;

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    (dir, store)
}

// a store with the synthetic session imported, and the file it came from
fn imported(drs: bool) -> (TempDir, Store, IbtFile) {
    let (dir, store) = new_store();
    let file: IbtFile = IbtFile::parse(full_session(drs, &[], 0..0)).unwrap();
    import_file(&store, &file).unwrap();
    (dir, store, file)
}

fn lap_rows(file: &IbtFile, number: u16) -> Vec<usize> {
    let laps: Vec<Lap> = split_laps(&LapChannels::read(file).unwrap());
    laps.into_iter()
        .find(|lap| lap.number == number)
        .unwrap()
        .rows
}

fn series<'a>(list: &'a [Series], name: &str) -> &'a Vec<f64> {
    &list
        .iter()
        .find(|series| series.name == name)
        .unwrap_or_else(|| panic!("no {name} series"))
        .values
}

fn names(list: &[Series]) -> Vec<&str> {
    list.iter().map(|series| series.name.as_str()).collect()
}

// the file's value of a channel at each row, the way the chunk stored it (f32), as f64
fn from_file(file: &IbtFile, channel: &str, rows: &[usize]) -> Vec<f64> {
    let column: Vec<f64> = file.column_f64(channel).unwrap();
    rows.iter().map(|&row| column[row] as f32 as f64).collect()
}

// ---------- sessions ----------

#[test]
fn an_empty_store_has_no_sessions() {
    let (_dir, store) = new_store();
    assert!(list_sessions(&store).unwrap().is_empty());
}

#[test]
fn list_sessions_finds_the_imported_session() {
    let (_dir, store, _file) = imported(false);
    let sessions: Vec<SessionMeta> = list_sessions(&store).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].session_id, sessions[0].driver_id),
        (SESSION, DRIVER)
    );
    assert_eq!(sessions[0].laps.len(), 3);
}

#[test]
fn read_session_gives_the_metadata_and_refuses_an_unknown_one() {
    let (_dir, store, _file) = imported(false);
    assert_eq!(read_session(&store, SESSION, DRIVER).unwrap().track_id, 523);
    assert!(matches!(
        read_session(&store, SESSION + 1, DRIVER),
        Err(ReadError::SessionNotFound)
    ));
    assert!(matches!(
        read_session(&store, SESSION, DRIVER + 1),
        Err(ReadError::SessionNotFound)
    ));
}

// ---------- a lap ----------

#[test]
fn read_lap_gives_every_row_of_the_lap() {
    let (_dir, store, file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    let rows: Vec<usize> = lap_rows(&file, 1);

    assert_eq!(lap.lap.number, 1);
    assert!(lap.lap.complete);
    assert_eq!(lap.time.len(), rows.len());
    assert_eq!(
        series(&lap.channels, "speed"),
        &from_file(&file, "Speed", &rows)
    );
}

#[test]
fn time_is_seconds_since_the_lap_crossed_the_line() {
    let (_dir, store, _file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();

    assert!(
        (lap.start_time - 12.995).abs() < 0.0001,
        "{}",
        lap.start_time
    );
    assert_eq!(Some(lap.start_time), lap.lap.start_time);
    // the first row is 0.005 s after the line, not at 0: times count from the line crossing
    assert!((lap.time[0] - 0.005).abs() < 2e-6, "{}", lap.time[0]);
    // the last row is the sample just before the line at the end of the lap (no lap clock in
    // the synthetic file: the line is where the lap fraction wraps). 1 us of slack: chunks
    // store whole microseconds
    let lap_time: f64 = lap.lap.lap_time.unwrap();
    let last: f64 = *lap.time.last().unwrap();
    assert!(
        last < lap_time && last > lap_time - 1.0 / 60.0 - 1e-6,
        "{last} vs {lap_time}"
    );
    // rows 1/60 s apart, to the microsecond (the chunks store whole us)
    for pair in lap.time.windows(2) {
        assert!((pair[1] - pair[0] - 1.0 / 60.0).abs() < 2e-6, "{pair:?}");
    }
}

#[test]
fn a_lap_that_started_mid_lap_starts_at_its_first_row() {
    // lap 0 has no line crossing at its start: its times count from its first row
    let (_dir, store, _file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 0).unwrap();
    assert_eq!(lap.lap.start_time, None);
    assert_eq!(lap.time[0], 0.0);
    assert!((lap.start_time - 10.0).abs() < 1e-6, "{}", lap.start_time);
}

#[test]
fn channels_are_named_from_the_catalog_and_time_is_not_one_of_them() {
    let (_dir, store, _file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    let mut got: Vec<&str> = names(&lap.channels);
    got.sort();
    let mut expected: Vec<&str> = vec![
        "lap_dist",
        "lap_dist_pct",
        "speed",
        "throttle",
        "brake",
        "clutch",
        "throttle_car",
        "brake_car",
        "clutch_car",
        "steering",
        "gear",
        "rpm",
    ];
    expected.sort();
    assert_eq!(got, expected);
    // every channel has a value for every row
    for channel in &lap.channels {
        assert_eq!(channel.values.len(), lap.time.len(), "{}", channel.name);
    }
}

#[test]
fn values_come_back_as_stored() {
    let (_dir, store, file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    let rows: Vec<usize> = lap_rows(&file, 1);

    assert_eq!(
        series(&lap.channels, "throttle"),
        &from_file(&file, "ThrottleRaw", &rows)
    );
    assert_eq!(
        series(&lap.channels, "throttle_car"),
        &from_file(&file, "Throttle", &rows)
    );
    assert_eq!(
        series(&lap.channels, "brake"),
        &from_file(&file, "BrakeRaw", &rows)
    );
    // stored flipped by the import (1 = pressed), read back as stored
    let flipped: Vec<f64> = from_file(&file, "ClutchRaw", &rows)
        .iter()
        .map(|value| (1.0 - *value as f32) as f64)
        .collect();
    assert_eq!(series(&lap.channels, "clutch"), &flipped);
    // gear: whole numbers, reverse included
    let gears: Vec<f64> = file
        .column_i32("Gear")
        .unwrap()
        .iter()
        .map(|g| *g as f64)
        .collect();
    let expected: Vec<f64> = rows.iter().map(|&row| gears[row]).collect();
    assert_eq!(series(&lap.channels, "gear"), &expected);
}

#[test]
fn drs_is_there_only_when_the_file_had_it() {
    for drs in [false, true] {
        let (_dir, store, _file) = imported(drs);
        let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
        assert_eq!(names(&lap.channels).contains(&"drs"), drs);
    }
}

#[test]
fn position_has_lat_lon_alt_for_the_same_rows() {
    let (_dir, store, file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    let rows: Vec<usize> = lap_rows(&file, 1);

    assert_eq!(names(&lap.position), vec!["lat", "lon", "alt"]);
    // lat / lon exact: stored as f64
    let lat: Vec<f64> = file.column_f64("Lat").unwrap();
    assert_eq!(
        series(&lap.position, "lat"),
        &rows.iter().map(|&row| lat[row]).collect::<Vec<f64>>()
    );
    assert_eq!(series(&lap.position, "alt").len(), lap.time.len());
}

#[test]
fn an_unknown_lap_is_lap_not_found() {
    let (_dir, store, _file) = imported(false);
    assert!(matches!(
        read_lap(&store, SESSION, DRIVER, 9),
        Err(ReadError::LapNotFound(9))
    ));
    assert!(matches!(
        read_lap(&store, SESSION + 1, DRIVER, 1),
        Err(ReadError::SessionNotFound)
    ));
}

#[test]
fn laps_next_to_each_other_do_not_mix() {
    // lap 1 ends where lap 2 starts: no row of one shows up in the other
    let (_dir, store, file) = imported(false);
    let lap1: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    let lap2: LapData = read_lap(&store, SESSION, DRIVER, 2).unwrap();
    assert_eq!(lap1.time.len(), lap_rows(&file, 1).len());
    assert_eq!(lap2.time.len(), lap_rows(&file, 2).len());
    let end_of_1: f64 = lap1.start_time + lap1.time.last().unwrap();
    let start_of_2: f64 = lap2.start_time + lap2.time[0];
    assert!(end_of_1 < start_of_2);
}

#[test]
fn telemetry_and_position_that_disagree_are_an_error() {
    // a position chunk with one row less (a bug, a bad file from a friend): reading the lap
    // must refuse, not hand back positions that are one row off from the telemetry
    let (_dir, store, _file) = imported(false);
    let (start, end) = lap_range(SIM_POSITION, SESSION, DRIVER, 1);
    let first: KeyValue = store.scan(&start, &end).unwrap().remove(0);
    let chunk: Chunk = Chunk::decode(&first.value).unwrap();
    let shorter: Vec<Column> = chunk
        .columns()
        .iter()
        .map(|column| Column {
            id: column.id,
            data: match &column.data {
                ColumnData::U32(values) => ColumnData::U32(values[..values.len() - 1].to_vec()),
                ColumnData::F32(values) => ColumnData::F32(values[..values.len() - 1].to_vec()),
                ColumnData::F64(values) => ColumnData::F64(values[..values.len() - 1].to_vec()),
                other => panic!("unexpected position column {other:?}"),
            },
        })
        .collect();
    let value: Vec<u8> = Chunk::new(chunk.start_us(), shorter).unwrap().encode();
    store.put(first.key, value).unwrap();

    assert!(matches!(
        read_lap(&store, SESSION, DRIVER, 1),
        Err(ReadError::Uneven)
    ));
}

#[test]
fn a_chunk_missing_a_channel_is_an_error() {
    // one telemetry chunk without rpm: the rpm series would be shorter than the time, and
    // every value after the gap would sit at the wrong row. refuse instead
    let (_dir, store, _file) = imported(false);
    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    let first: KeyValue = store.scan(&start, &end).unwrap().remove(0);
    let chunk: Chunk = Chunk::decode(&first.value).unwrap();
    let without_rpm: Vec<Column> = chunk
        .columns()
        .iter()
        .filter(|column| column.id != RPM)
        .cloned()
        .collect();
    let value: Vec<u8> = Chunk::new(chunk.start_us(), without_rpm).unwrap().encode();
    store.put(first.key, value).unwrap();

    assert!(matches!(
        read_lap(&store, SESSION, DRIVER, 1),
        Err(ReadError::Uneven)
    ));
}

// ---------- the real files in data/ (git ignored, skipped where they're missing) ----------

fn real_file(name: &str) -> Option<PathBuf> {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("data")
        .join(name);
    if path.exists() {
        Some(path)
    } else {
        eprintln!("skipped: {} not found", path.display());
        None
    }
}

#[test]
fn the_w13s_fastest_lap_reads_back_whole() {
    let Some(path) = real_file("mercedesw13_spa 2024 up 2026-11-16 14-51-59.ibt") else {
        return;
    };
    let (_dir, store) = new_store();
    let summary = import_ibt(&store, &path).unwrap();
    let lap: LapData = read_lap(&store, summary.session_id, summary.driver_id, 2).unwrap();

    // lap 2 is 124.773 s (IMPORT.md). iRacing's timing line is ~0.4-0.8 m before the point where
    // the lap fraction wraps (ibt/laps.rs), so the lap's rows start a little after start_time
    // and end a little after start_time + lap_time: measured 0.026 s and 0.003 s. a few samples
    // of slack either side
    let lap_time: f64 = lap.lap.lap_time.unwrap();
    assert!((lap_time - 124.773).abs() < 0.001, "{lap_time}");
    assert!(lap.time[0] >= 0.0 && lap.time[0] < 0.1, "{}", lap.time[0]);
    let last: f64 = *lap.time.last().unwrap();
    assert!((last - lap_time).abs() < 0.1, "{last} vs {lap_time}");
    // the W13 has DRS, and tops out around 295 km/h on this lap (measured 82.0 m/s)
    assert!(names(&lap.channels).contains(&"drs"));
    let top: f64 = series(&lap.channels, "speed")
        .iter()
        .cloned()
        .fold(0.0, f64::max);
    assert!(top > 250.0 / 3.6, "top speed {top} m/s");
    // the lap fraction runs 0 -> 1 across the lap
    let pct: &Vec<f64> = series(&lap.channels, "lap_dist_pct");
    assert!(pct[0] < 0.01 && *pct.last().unwrap() > 0.99);
}

// ---------- F1 (OpenF1): Claude's tests for md-notes/f1-compare-decisions.md step 2 ----------
// the saved OpenF1 session: Verstappen, Spa 2023 qualifying, laps 12 (pit out), 13, 21 (pole)

fn f1_imported() -> (TempDir, Store, crate::openf1::types::CachedSession) {
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    let (dir, store) = new_store();
    crate::openf1::import::import_openf1(&store, &root, 9135, 1).unwrap();
    let session = crate::openf1::types::CachedSession::load(&root, 9135, 1).unwrap();
    (dir, store, session)
}

fn f1_lap_rows(
    session: &crate::openf1::types::CachedSession,
    number: u16,
) -> crate::openf1::laps::F1Lap {
    crate::openf1::laps::split_laps(session)
        .into_iter()
        .find(|lap| lap.number == number)
        .unwrap()
}

#[test]
fn sim_position_time_is_the_telemetry_time() {
    // one iRacing row feeds both streams
    let (_dir, store, _file) = imported(false);
    let lap: LapData = read_lap(&store, SESSION, DRIVER, 1).unwrap();
    assert_eq!(lap.position_time, lap.time);
}

#[test]
fn list_f1_gives_every_driver_with_his_session() {
    let (_dir, store, _session) = f1_imported();
    let list: Vec<F1Entry> = list_f1(&store).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].session.session_key, 9135);
    assert_eq!(list[0].session.session_name, "Qualifying");
    assert_eq!(list[0].driver.driver_number, 1);
    assert_eq!(list[0].driver.full_name, "Max VERSTAPPEN");
}

#[test]
fn sim_and_f1_lists_keep_to_their_own_data() {
    let (_dir, store, _session) = f1_imported();
    import_file(
        &store,
        &IbtFile::parse(full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
    assert_eq!(list_sessions(&store).unwrap().len(), 1);
    assert_eq!(list_f1(&store).unwrap().len(), 1);
}

#[test]
fn read_f1_driver_and_an_unknown_one() {
    let (_dir, store, _session) = f1_imported();
    assert_eq!(read_f1_driver(&store, 9135, 1).unwrap().name_acronym, "VER");
    assert!(matches!(
        read_f1_driver(&store, 9135, 16),
        Err(ReadError::SessionNotFound)
    ));
    assert!(matches!(
        read_f1_driver(&store, 9141, 1),
        Err(ReadError::SessionNotFound)
    ));
}

#[test]
fn read_f1_lap_gives_the_pole_lap() {
    let (_dir, store, session) = f1_imported();
    let lap: LapData = read_f1_lap(&store, 9135, 1, 21).unwrap();
    let rows = f1_lap_rows(&session, 21);

    assert_eq!(lap.lap.number, 21);
    assert!(lap.lap.complete);
    assert_eq!(lap.lap.lap_time, Some(106.168));
    // session seconds at the line: 1 h 14 min 44.730 s after the session started
    assert!(
        (lap.start_time - 4484.730).abs() < 1e-6,
        "{}",
        lap.start_time
    );
    assert_eq!(lap.time.len(), rows.car_rows.len());
    assert_eq!(lap.position_time.len(), rows.location_rows.len());
}

#[test]
fn f1_times_count_from_the_line() {
    let (_dir, store, session) = f1_imported();
    let lap: LapData = read_f1_lap(&store, 9135, 1, 21).unwrap();
    let rows = f1_lap_rows(&session, 21);
    // each sample's time is its own date minus the lap's start, to the microsecond
    for (k, row) in rows.car_rows.clone().enumerate() {
        let expected: f64 = (session.car_us[row] - rows.start_us) as f64 / 1e6;
        assert!((lap.time[k] - expected).abs() < 2e-6, "row {row}");
    }
    for (k, row) in rows.location_rows.clone().enumerate() {
        let expected: f64 = (session.location_us[row] - rows.start_us) as f64 / 1e6;
        assert!((lap.position_time[k] - expected).abs() < 2e-6, "row {row}");
    }
    // the first car sample is a few hundredths after the line, the last before 106.168
    assert!(lap.time[0] >= 0.0 && lap.time[0] < 0.3, "{}", lap.time[0]);
    assert!(*lap.time.last().unwrap() < 106.168);
}

#[test]
fn f1_channels_are_what_openf1_sends() {
    let (_dir, store, session) = f1_imported();
    let lap: LapData = read_f1_lap(&store, 9135, 1, 21).unwrap();
    let mut got: Vec<&str> = names(&lap.channels);
    got.sort();
    let mut expected: Vec<&str> = vec![
        "lap_dist",
        "lap_dist_pct",
        "speed",
        "throttle",
        "brake",
        "gear",
        "rpm",
        "drs",
    ];
    expected.sort();
    assert_eq!(got, expected);
    assert_eq!(names(&lap.position), vec!["x", "y", "z"]);

    // values back in our units: speed in m/s, throttle 0..1
    let rows = f1_lap_rows(&session, 21);
    let speed: Vec<f64> = session.car[rows.car_rows.clone()]
        .iter()
        .map(|sample| (sample.speed / 3.6) as f32 as f64)
        .collect();
    assert_eq!(series(&lap.channels, "speed"), &speed);
    let lap_dist: &Vec<f64> = series(&lap.channels, "lap_dist");
    assert!(*lap_dist.last().unwrap() > 6900.0 && *lap_dist.last().unwrap() <= 7004.0);
}

#[test]
fn an_unknown_f1_lap_is_lap_not_found() {
    let (_dir, store, _session) = f1_imported();
    assert!(matches!(
        read_f1_lap(&store, 9135, 1, 99),
        Err(ReadError::LapNotFound(99))
    ));
    assert!(matches!(
        read_f1_lap(&store, 9135, 16, 21),
        Err(ReadError::SessionNotFound)
    ));
}

#[test]
fn every_f1_lap_reads_back_with_all_its_samples() {
    let (_dir, store, session) = f1_imported();
    for rows in crate::openf1::laps::split_laps(&session) {
        let lap: LapData = read_f1_lap(&store, 9135, 1, rows.number).unwrap();
        assert_eq!(lap.time.len(), rows.car_rows.len(), "lap {}", rows.number);
        assert_eq!(
            lap.position_time.len(),
            rows.location_rows.len(),
            "lap {}",
            rows.number
        );
        for channel in &lap.channels {
            assert_eq!(channel.values.len(), lap.time.len(), "{}", channel.name);
        }
        for column in &lap.position {
            assert_eq!(
                column.values.len(),
                lap.position_time.len(),
                "{}",
                column.name
            );
        }
    }
}
