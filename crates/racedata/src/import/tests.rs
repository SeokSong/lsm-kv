// written by Claude from md/IMPORT.md: the code in import.rs has to pass these. the synthetic
// files come from ibt/test_file.rs: every channel is a known function of the row number
use super::*;
use crate::chunk::{
    BRAKE, BRAKE_CAR, CLUTCH, CLUTCH_CAR, Chunk, ColumnData, DRS, GEAR, LAT, SPEED, THROTTLE,
    THROTTLE_CAR,
};
use crate::ibt::VarType;
use crate::ibt::test_file::{self, SESSION_INFO, START_DATE, TestChannel};
use crate::keys::{SIM_SESSION, lap_range};
use lsm_kv::config::Config;
use lsm_kv::store::KeyValue;
use std::ops::Range;
use std::path::PathBuf;
use tempfile::TempDir;

const SESSION: u32 = START_DATE as u32;
const DRIVER: u32 = 4242;

// ---------- a synthetic session ----------

// 60 Hz at constant speed, 30 s laps, starting at 0.9 of lap 0:
// lap 0 = the last 10% (incomplete), lap 1 = a full lap (complete), lap 2 = never finished
fn rows() -> Vec<(f64, i32, f64)> {
    let mut out: Vec<(f64, i32, f64)> = Vec::new();
    for row in 0.. {
        let time: f64 = 10.0 + row as f64 / 60.0;
        let distance: f64 = 0.9 + (time - 10.0) / 30.0;
        let lap: i32 = distance.floor() as i32;
        if lap > 2 {
            break;
        }
        // through f32 like the file stores it, so the cut sees the same fraction
        out.push((time, lap, (distance - lap as f64) as f32 as f64));
    }
    out
}

// every channel of md/IMPORT.md "Channels". each a different function of the row, so a swapped
// column shows up. leave_out drops channels by name (missing channel tests), off_track rows
// are dropped by split_laps like a car off the track
fn session_file(drs: bool, leave_out: &[&str], off_track: Range<usize>) -> Vec<u8> {
    let rows: Vec<(f64, i32, f64)> = rows();
    let by_row =
        |value: &dyn Fn(usize) -> f64| -> Vec<f64> { (0..rows.len()).map(value).collect() };
    let mut channels: Vec<TestChannel> = vec![
        TestChannel::new("SessionTime", VarType::Double, by_row(&|r| rows[r].0)),
        TestChannel::new("Lap", VarType::Int, by_row(&|r| rows[r].1 as f64)),
        TestChannel::new("LapDistPct", VarType::Float, by_row(&|r| rows[r].2)),
        TestChannel::new(
            "IsOnTrack",
            VarType::Bool,
            by_row(&|r| !off_track.contains(&r) as u8 as f64),
        ),
        TestChannel::new("OnPitRoad", VarType::Bool, by_row(&|_| 0.0)),
        TestChannel::new("LapDist", VarType::Float, by_row(&|r| rows[r].2 * 6929.3)),
        TestChannel::new(
            "Speed",
            VarType::Float,
            by_row(&|r| 50.0 + (r % 100) as f64 * 0.5),
        ),
        TestChannel::new(
            "ThrottleRaw",
            VarType::Float,
            by_row(&|r| (r % 10) as f64 / 10.0),
        ),
        TestChannel::new(
            "Throttle",
            VarType::Float,
            by_row(&|r| (r % 10) as f64 / 20.0),
        ),
        TestChannel::new(
            "BrakeRaw",
            VarType::Float,
            by_row(&|r| (r % 7) as f64 / 7.0),
        ),
        TestChannel::new("Brake", VarType::Float, by_row(&|r| (r % 7) as f64 / 14.0)),
        // the file's clutch: 1 = released. pressed for a few rows every 50
        TestChannel::new(
            "ClutchRaw",
            VarType::Float,
            by_row(&|r| if r % 50 < 3 { 0.0 } else { 1.0 }),
        ),
        TestChannel::new(
            "Clutch",
            VarType::Float,
            by_row(&|r| if r % 50 < 5 { 0.25 } else { 1.0 }),
        ),
        TestChannel::new(
            "SteeringWheelAngle",
            VarType::Float,
            by_row(&|r| (r % 30) as f64 * 0.01 - 0.15),
        ),
        TestChannel::new("Gear", VarType::Int, by_row(&|r| (r % 8) as f64 - 1.0)),
        TestChannel::new(
            "RPM",
            VarType::Float,
            by_row(&|r| 6000.0 + (r % 1000) as f64),
        ),
        TestChannel::new(
            "Lat",
            VarType::Double,
            by_row(&|r| 50.437_123_456 + r as f64 * 1e-7),
        ),
        TestChannel::new(
            "Lon",
            VarType::Double,
            by_row(&|r| 5.971_987_654 + r as f64 * 1e-7),
        ),
        TestChannel::new("Alt", VarType::Float, by_row(&|r| 400.0 + (r % 10) as f64)),
    ];
    if drs {
        channels.push(TestChannel::new(
            "DRS_Status",
            VarType::Int,
            by_row(&|r| (r % 4) as f64),
        ));
    }
    channels.retain(|channel| !leave_out.contains(&channel.name));
    test_file::ibt_bytes(&channels, SESSION_INFO)
}

fn parse(bytes: Vec<u8>) -> IbtFile {
    IbtFile::parse(bytes).unwrap()
}

fn new_store() -> (TempDir, Store) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    (dir, store)
}

fn everything(store: &Store) -> Vec<KeyValue> {
    store.scan(&[0x00], &[0xFF]).unwrap()
}

// the laps the import should have seen, from the ibt code it builds on
fn laps_of(file: &IbtFile) -> Vec<Lap> {
    split_laps(&LapChannels::read(file).unwrap())
}

fn decode_all(entries: &[KeyValue]) -> Vec<Chunk> {
    entries
        .iter()
        .map(|entry| Chunk::decode(&entry.value).unwrap())
        .collect()
}

fn f32s(chunks: &[Chunk], id: u16) -> Vec<f32> {
    chunks
        .iter()
        .flat_map(|chunk| match chunk.column(id) {
            Some(ColumnData::F32(values)) => values.clone(),
            other => panic!("column {id} should be f32, got {other:?}"),
        })
        .collect()
}

// the file's value of a channel at each row, as the chunk should hold it
fn expected_f32(file: &IbtFile, name: &str, rows: &[usize]) -> Vec<f32> {
    let column: Vec<f64> = file.column_f64(name).unwrap();
    rows.iter().map(|&row| column[row] as f32).collect()
}

fn read_meta(store: &Store) -> SessionMeta {
    let bytes: Vec<u8> = store.get(&session_key(SESSION, DRIVER)).unwrap().unwrap();
    SessionMeta::decode(&bytes).unwrap()
}

// ---------- the import ----------

#[test]
fn the_synthetic_session_has_the_laps_the_tests_expect() {
    // not the import: a check that the fake file is what the other tests assume
    let laps: Vec<Lap> = laps_of(&parse(session_file(false, &[], 0..0)));
    let summary: Vec<(u16, bool)> = laps.iter().map(|lap| (lap.number, lap.complete)).collect();
    assert_eq!(summary, vec![(0, false), (1, true), (2, false)]);
}

#[test]
fn the_summary_counts_laps_and_chunks() {
    let (_dir, store) = new_store();
    let summary: ImportSummary =
        import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();

    assert_eq!(summary.session_id, SESSION);
    assert_eq!(summary.driver_id, DRIVER);
    assert_eq!(summary.laps, 3);
    assert_eq!(summary.complete_laps, 1);
    // every chunk key plus the one metadata key
    assert_eq!(summary.chunks + 1, everything(&store).len());
    assert!(summary.bytes > 0);
}

#[test]
fn keys_are_telemetry_then_position_then_one_metadata() {
    let (_dir, store) = new_store();
    import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();
    let all: Vec<KeyValue> = everything(&store);

    let namespaces: Vec<u8> = all.iter().map(|entry| entry.key[0]).collect();
    let telemetry: usize = namespaces.iter().filter(|ns| **ns == SIM_TELEMETRY).count();
    let position: usize = namespaces.iter().filter(|ns| **ns == SIM_POSITION).count();
    assert_eq!(
        telemetry, position,
        "every piece has a telemetry and a position chunk"
    );
    assert_eq!(
        namespaces.iter().filter(|ns| **ns == SIM_SESSION).count(),
        1
    );

    // the same (lap, sector, chunk) list in both streams
    for i in 0..telemetry {
        assert_eq!(all[i].key[1..], all[telemetry + i].key[1..]);
    }
}

#[test]
fn chunk_numbers_count_up_from_zero_in_each_sector() {
    let (_dir, store) = new_store();
    import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();
    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    let keys: Vec<(u8, u16)> = store
        .scan(&start, &end)
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry.key[11],
                u16::from_be_bytes([entry.key[12], entry.key[13]]),
            )
        })
        .collect();

    // lap 1 is a full lap at Spa: official F1 lines, sectors 1, 2, 3
    let sectors: Vec<u8> = {
        let mut sectors: Vec<u8> = keys.iter().map(|(sector, _)| *sector).collect();
        sectors.dedup();
        sectors
    };
    assert_eq!(sectors, vec![1, 2, 3]);
    for sector in 1..=3 {
        let chunks: Vec<u16> = keys
            .iter()
            .filter(|key| key.0 == sector)
            .map(|key| key.1)
            .collect();
        assert_eq!(
            chunks,
            (0..chunks.len() as u16).collect::<Vec<u16>>(),
            "sector {sector}"
        );
    }
    // sector 1 is 0.3231 of a 1,800 row lap, more than one chunk holds
    assert!(
        keys.iter()
            .any(|&(sector, chunk)| sector == 1 && chunk == 1)
    );
}

#[test]
fn a_lap_scans_back_with_every_row_and_value() {
    let (_dir, store) = new_store();
    let file: IbtFile = parse(session_file(false, &[], 0..0));
    import_file(&store, &file).unwrap();
    let lap_rows: Vec<usize> = laps_of(&file)[1].rows.clone();

    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    let chunks: Vec<Chunk> = decode_all(&store.scan(&start, &end).unwrap());

    let rows: usize = chunks.iter().map(|chunk| chunk.row_count()).sum();
    assert_eq!(rows, lap_rows.len());
    assert_eq!(
        f32s(&chunks, SPEED),
        expected_f32(&file, "Speed", &lap_rows)
    );
    // the driver's pedal and what the car got, not swapped (I3)
    assert_eq!(
        f32s(&chunks, THROTTLE),
        expected_f32(&file, "ThrottleRaw", &lap_rows)
    );
    assert_eq!(
        f32s(&chunks, THROTTLE_CAR),
        expected_f32(&file, "Throttle", &lap_rows)
    );
    assert_eq!(
        f32s(&chunks, BRAKE),
        expected_f32(&file, "BrakeRaw", &lap_rows)
    );
    assert_eq!(
        f32s(&chunks, BRAKE_CAR),
        expected_f32(&file, "Brake", &lap_rows)
    );

    // chunks follow each other in time: each starts at its first row's session time
    let time: Vec<f64> = file.column_f64("SessionTime").unwrap();
    let mut row: usize = 0;
    for chunk in &chunks {
        assert_eq!(chunk.start_us(), (time[lap_rows[row]] * 1e6).round() as u64);
        row += chunk.row_count();
    }
}

#[test]
fn clutch_is_stored_with_1_as_pressed() {
    let (_dir, store) = new_store();
    let file: IbtFile = parse(session_file(false, &[], 0..0));
    import_file(&store, &file).unwrap();
    let lap_rows: Vec<usize> = laps_of(&file)[1].rows.clone();
    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    let chunks: Vec<Chunk> = decode_all(&store.scan(&start, &end).unwrap());

    let flip = |values: Vec<f32>| -> Vec<f32> { values.iter().map(|value| 1.0 - value).collect() };
    assert_eq!(
        f32s(&chunks, CLUTCH),
        flip(expected_f32(&file, "ClutchRaw", &lap_rows))
    );
    assert_eq!(
        f32s(&chunks, CLUTCH_CAR),
        flip(expected_f32(&file, "Clutch", &lap_rows))
    );
}

#[test]
fn gear_and_position_come_through() {
    let (_dir, store) = new_store();
    let file: IbtFile = parse(session_file(false, &[], 0..0));
    import_file(&store, &file).unwrap();
    let lap_rows: Vec<usize> = laps_of(&file)[1].rows.clone();

    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    let telemetry: Vec<Chunk> = decode_all(&store.scan(&start, &end).unwrap());
    let gears: Vec<i8> = telemetry
        .iter()
        .flat_map(|chunk| match chunk.column(GEAR) {
            Some(ColumnData::I8(values)) => values.clone(),
            other => panic!("gear should be i8, got {other:?}"),
        })
        .collect();
    let file_gears: Vec<i32> = file.column_i32("Gear").unwrap();
    assert_eq!(
        gears,
        lap_rows
            .iter()
            .map(|&row| file_gears[row] as i8)
            .collect::<Vec<i8>>()
    );

    let (start, end) = lap_range(SIM_POSITION, SESSION, DRIVER, 1);
    let position: Vec<Chunk> = decode_all(&store.scan(&start, &end).unwrap());
    let lat: Vec<f64> = position
        .iter()
        .flat_map(|chunk| match chunk.column(LAT) {
            Some(ColumnData::F64(values)) => values.clone(),
            other => panic!("lat should be f64, got {other:?}"),
        })
        .collect();
    let file_lat: Vec<f64> = file.column_f64("Lat").unwrap();
    assert_eq!(
        lat,
        lap_rows
            .iter()
            .map(|&row| file_lat[row])
            .collect::<Vec<f64>>()
    );
    // telemetry and position of a piece share their times
    for (t, p) in telemetry.iter().zip(&position) {
        assert_eq!(t.start_us(), p.start_us());
        assert_eq!(t.time(), p.time());
    }
}

#[test]
fn drs_is_stored_only_when_the_file_has_it() {
    for drs in [false, true] {
        let (_dir, store) = new_store();
        import_file(&store, &parse(session_file(drs, &[], 0..0))).unwrap();
        let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
        for chunk in decode_all(&store.scan(&start, &end).unwrap()) {
            assert_eq!(chunk.column(DRS).is_some(), drs);
        }
    }
}

// ---------- the metadata ----------

#[test]
fn the_metadata_lists_every_lap_with_times_for_complete_ones() {
    let (_dir, store) = new_store();
    import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();
    let meta: SessionMeta = read_meta(&store);

    assert_eq!(meta.version, VERSION);
    assert_eq!(meta.source, "iracing");
    assert_eq!((meta.session_id, meta.driver_id), (SESSION, DRIVER));
    // the own car only
    assert_eq!(meta.driver_name, "Me: The Driver");
    assert_eq!(meta.car, "Mercedes-AMG W13 E Performance");
    assert_eq!(meta.track_id, 523);
    assert_eq!(meta.tick_rate, 60);
    // Spa is in the track table: the keys use the official F1 lines
    assert_eq!(meta.key_sector_source, "f1");
    assert_eq!(meta.key_sector_lines, vec![0.3231, 0.7244]);
    // iRacing's split points without the 0 at the start
    assert_eq!(meta.iracing_splits, vec![0.313076, 0.522864, 0.723114]);

    let laps: Vec<(u16, bool)> = meta
        .laps
        .iter()
        .map(|lap| (lap.number, lap.complete))
        .collect();
    assert_eq!(laps, vec![(0, false), (1, true), (2, false)]);

    let lap: &LapMeta = &meta.laps[1];
    assert!(!lap.pit_lap);
    let lap_time: f64 = lap.lap_time.unwrap();
    assert!((lap_time - 30.0).abs() < 0.001, "{lap_time}");
    let sectors: &Vec<f64> = lap.key_sector_times.as_ref().unwrap();
    assert_eq!(sectors.len(), 3);
    assert!((sectors.iter().sum::<f64>() - lap_time).abs() < 1e-9);
    assert_eq!(lap.iracing_split_times.as_ref().unwrap().len(), 4);

    // incomplete laps have no times
    for lap in [&meta.laps[0], &meta.laps[2]] {
        assert_eq!(lap.lap_time, None);
        assert_eq!(lap.key_sector_times, None);
        assert_eq!(lap.iracing_split_times, None);
    }
}

#[test]
fn a_broken_lap_is_stored_but_gets_no_times() {
    // lap 1 is rows 180-1979. 10 rows off track in the middle: it still starts and ends at the
    // line, but it isn't clean, so no lap or sector times (only complete laps get them)
    let (_dir, store) = new_store();
    import_file(&store, &parse(session_file(false, &[], 1000..1010))).unwrap();
    let lap: &LapMeta = &read_meta(&store).laps[1];
    assert_eq!(lap.number, 1);
    assert!(!lap.complete);
    assert_eq!(lap.lap_time, None);
    assert_eq!(lap.key_sector_times, None);
    // the rows are still there (I1: every lap is stored)
    let (start, end) = lap_range(SIM_TELEMETRY, SESSION, DRIVER, 1);
    assert!(!store.scan(&start, &end).unwrap().is_empty());
}

#[test]
fn nobody_else_from_the_session_info_is_stored() {
    // privacy (IBT.md): the file lists every driver, only the own car may reach the store
    let (_dir, store) = new_store();
    import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();
    for entry in everything(&store) {
        let text: String = String::from_utf8_lossy(&entry.value).to_string();
        assert!(!text.contains("Somebody Else"));
        assert!(!text.contains("Ford Mustang"));
    }
}

// ---------- refusals ----------

#[test]
fn importing_the_same_session_twice_is_refused_and_changes_nothing() {
    let (_dir, store) = new_store();
    let bytes: Vec<u8> = session_file(false, &[], 0..0);
    import_file(&store, &parse(bytes.clone())).unwrap();
    let before: Vec<KeyValue> = everything(&store);

    let again = import_file(&store, &parse(bytes));
    assert!(
        matches!(again, Err(ImportError::AlreadyImported)),
        "{again:?}"
    );
    assert_eq!(everything(&store), before);
}

#[test]
fn a_missing_channel_is_an_error_and_nothing_is_stored() {
    for name in ["Speed", "ThrottleRaw", "Clutch", "Gear", "Lat", "Alt"] {
        let (_dir, store) = new_store();
        let result = import_file(&store, &parse(session_file(false, &[name], 0..0)));
        assert!(
            matches!(result, Err(ImportError::Ibt(IbtError::MissingChannel(missing))) if missing == name),
            "{name}: {result:?}"
        );
        assert!(everything(&store).is_empty());
    }
}

#[test]
fn a_file_never_on_track_has_no_laps() {
    let (_dir, store) = new_store();
    let result = import_file(&store, &parse(session_file(false, &[], 0..usize::MAX)));
    assert!(matches!(result, Err(ImportError::NoLaps)), "{result:?}");
    assert!(everything(&store).is_empty());
}

#[test]
fn import_ibt_reads_the_file_from_disk() {
    let (dir, store) = new_store();
    let path: PathBuf = dir.path().join("session.ibt");
    std::fs::write(&path, session_file(false, &[], 0..0)).unwrap();
    let summary: ImportSummary = import_ibt(&store, &path).unwrap();
    assert_eq!(summary.laps, 3);

    let missing = import_ibt(&store, &dir.path().join("not-there.ibt"));
    assert!(
        matches!(missing, Err(ImportError::Ibt(IbtError::Io(_)))),
        "{missing:?}"
    );
}

#[test]
fn the_data_survives_a_reopen() {
    let dir: TempDir = TempDir::new().unwrap();
    let before: Vec<KeyValue> = {
        let store: Store = Store::open(dir.path(), Config::default()).unwrap();
        import_file(&store, &parse(session_file(false, &[], 0..0))).unwrap();
        everything(&store)
    };
    let store: Store = Store::open(dir.path(), Config::default()).unwrap();
    assert_eq!(everything(&store), before);
}

// ---------- the real files in data/ (git ignored, skipped where they're missing) ----------

fn real_files() -> Vec<PathBuf> {
    let dir: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("skipped: {} not found", dir.display());
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "ibt"))
        .collect();
    files.sort();
    files
}

#[test]
fn every_real_file_imports_and_its_fastest_lap_scans_back() {
    // all into one store: different sessions never overlap
    let (_dir, store) = new_store();
    for path in real_files() {
        let file: IbtFile = IbtFile::open(&path).unwrap();
        let info: SessionInfo = SessionInfo::read(&file).unwrap();
        let laps: Vec<Lap> = laps_of(&file);
        let summary: ImportSummary = import_ibt(&store, &path).unwrap();
        let name = path.file_name().unwrap().to_string_lossy();

        let bytes: Vec<u8> = store
            .get(&session_key(info.session_id, info.driver_id))
            .unwrap()
            .unwrap();
        let meta: SessionMeta = SessionMeta::decode(&bytes).unwrap();
        assert_eq!(meta.laps.len(), laps.len(), "{name}");
        assert_eq!(
            summary.complete_laps,
            laps.iter().filter(|lap| lap.complete).count(),
            "{name}"
        );

        let Some(fastest) = meta
            .laps
            .iter()
            .filter(|lap| lap.complete)
            .min_by(|a, b| a.lap_time.unwrap().total_cmp(&b.lap_time.unwrap()))
        else {
            continue;
        };
        let lap_rows: usize = laps
            .iter()
            .find(|lap| lap.number == fastest.number)
            .unwrap()
            .rows
            .len();
        let (start, end) = lap_range(
            SIM_TELEMETRY,
            info.session_id,
            info.driver_id,
            fastest.number,
        );
        let chunks: Vec<Chunk> = decode_all(&store.scan(&start, &end).unwrap());
        assert_eq!(
            chunks.iter().map(|chunk| chunk.row_count()).sum::<usize>(),
            lap_rows,
            "{name}"
        );
        // the W13 is the only car with DRS
        let has_drs: bool = file.var("DRS_Status").is_some();
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.column(DRS).is_some() == has_drs),
            "{name}"
        );
    }
}
