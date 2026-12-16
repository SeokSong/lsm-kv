// written by Claude from md/OPENF1.md: the code in types.rs has to pass these.
// the saved session: crates/racedata/testdata/openf1/9135/ (Verstappen, Spa 2023 qualifying,
// laps 12, 13, 21, and drivers 1 and 16 in drivers.json)
use super::*;
use crate::openf1::time::parse_date;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1")
}

fn loaded() -> CachedSession {
    CachedSession::load(&testdata(), 9135, 1).unwrap()
}

#[test]
fn the_session() {
    let session: Session = loaded().session;
    assert_eq!(session.session_key, 9135);
    assert_eq!(session.session_name, "Qualifying");
    assert_eq!(session.session_type, "Qualifying");
    assert_eq!(session.circuit_key, 7);
    assert_eq!(session.circuit_short_name, "Spa-Francorchamps");
    assert_eq!(session.year, 2023);
    assert_eq!(session.date_start, "2023-07-28T15:00:00+00:00");
}

#[test]
fn the_driver_is_picked_out_of_the_list() {
    let driver: Driver = loaded().driver;
    assert_eq!(driver.driver_number, 1);
    assert_eq!(driver.full_name, "Max VERSTAPPEN");
    assert_eq!(driver.name_acronym, "VER");
    assert_eq!(driver.team_name.as_deref(), Some("Red Bull Racing"));
}

#[test]
fn the_laps_with_their_times_and_flags() {
    let laps: Vec<Lap> = loaded().laps;
    let numbers: Vec<u16> = laps.iter().map(|lap| lap.lap_number).collect();
    assert_eq!(numbers, vec![12, 13, 21]);

    let pit_out: &Lap = &laps[0];
    assert!(pit_out.is_pit_out_lap);
    assert_eq!(
        pit_out.date_start.as_deref(),
        Some("2023-07-28T15:43:08.436000+00:00")
    );

    // the pole lap, 1:46.168
    let pole: &Lap = &laps[2];
    assert!(!pole.is_pit_out_lap);
    assert_eq!(pole.lap_duration, Some(106.168));
    assert_eq!(pole.duration_sector_1, Some(31.204));
    assert_eq!(pole.duration_sector_2, Some(45.697));
    assert_eq!(pole.duration_sector_3, Some(29.267));
}

#[test]
fn a_lap_with_nulls_reads_as_none() {
    // lap 1 of a session: the out lap from the garage, no duration, no sector 1
    let lap: Lap = serde_json::from_str(
        r#"{"lap_number": 1, "date_start": "2023-07-28T15:11:48.141000+00:00", "lap_duration": null,
            "duration_sector_1": null, "duration_sector_2": 70.1, "duration_sector_3": null,
            "is_pit_out_lap": true, "i1_speed": null, "st_speed": 280}"#,
    )
    .unwrap();
    assert_eq!(lap.lap_duration, None);
    assert_eq!(lap.duration_sector_1, None);
    assert_eq!(lap.duration_sector_2, Some(70.1));
    assert!(lap.is_pit_out_lap);
}

#[test]
fn car_samples_with_every_channel() {
    let session: CachedSession = loaded();
    assert_eq!(session.car.len(), 1330);
    // the first saved sample: 80 km/h in 2nd, 35% throttle, DRS 9
    let first: &CarSample = &session.car[0];
    assert_eq!(first.date, "2023-07-28T15:43:07.436000+00:00");
    assert_eq!(first.speed, 80.0);
    assert_eq!(first.throttle, 35.0);
    assert_eq!(first.brake, 0.0);
    assert_eq!(first.n_gear, 2);
    assert_eq!(first.rpm, 6970.0);
    assert_eq!(first.drs, Some(9));
}

#[test]
fn location_samples() {
    let session: CachedSession = loaded();
    assert_eq!(session.location.len(), 1374);
    let first: &LocationSample = &session.location[0];
    assert_eq!(first.date, "2023-07-28T15:43:07.555000+00:00");
    assert_eq!((first.x, first.y, first.z), (-1770.0, 3670.0, 4096.0));
}

#[test]
fn every_sample_time_is_parsed_once_at_load() {
    // car_us[i] is car[i]'s date in unix microseconds, same for location
    let session: CachedSession = loaded();
    assert_eq!(session.car_us.len(), session.car.len());
    assert_eq!(session.location_us.len(), session.location.len());
    for (sample, us) in session.car.iter().zip(&session.car_us) {
        assert_eq!(parse_date(&sample.date), Some(*us));
    }
    for (sample, us) in session.location.iter().zip(&session.location_us) {
        assert_eq!(parse_date(&sample.date), Some(*us));
    }
    // and the session start
    assert_eq!(session.start_us, 1_690_556_400_000_000);
}

#[test]
fn samples_are_in_time_order() {
    let session: CachedSession = loaded();
    assert!(session.car_us.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!(
        session
            .location_us
            .windows(2)
            .all(|pair| pair[0] <= pair[1])
    );
}

// ---------- what can go wrong ----------

// a copy of the saved session in a temp dir, with one file changed
fn edited(file: &str, change: impl Fn(String) -> String) -> TempDir {
    let dir: TempDir = TempDir::new().unwrap();
    let from: PathBuf = testdata().join("9135");
    let to: PathBuf = dir.path().join("9135");
    std::fs::create_dir_all(to.join("1")).unwrap();
    for name in ["session.json", "drivers.json"] {
        std::fs::copy(from.join(name), to.join(name)).unwrap();
    }
    for name in ["laps.json", "car_data.json", "location.json"] {
        std::fs::copy(from.join("1").join(name), to.join("1").join(name)).unwrap();
    }
    let path: PathBuf = to.join(file);
    let text: String = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, change(text)).unwrap();
    dir
}

#[test]
fn a_driver_not_in_the_session_is_missing_driver() {
    assert!(matches!(
        CachedSession::load(&testdata(), 9135, 99),
        Err(OpenF1Error::MissingDriver(99))
    ));
}

#[test]
fn a_driver_in_the_list_but_not_fetched_is_an_io_error() {
    // driver 16 is in drivers.json, but nothing of his was saved
    let result = CachedSession::load(&testdata(), 9135, 16);
    assert!(matches!(result, Err(OpenF1Error::Io { .. })), "{result:?}");
}

#[test]
fn a_session_not_fetched_is_an_io_error() {
    let result = CachedSession::load(&testdata(), 1234, 1);
    assert!(matches!(result, Err(OpenF1Error::Io { .. })), "{result:?}");
}

#[test]
fn an_io_error_names_the_file() {
    let Err(OpenF1Error::Io { path, .. }) = CachedSession::load(&testdata(), 1234, 1) else {
        panic!("expected an io error");
    };
    assert!(path.ends_with("1234/session.json"), "{}", path.display());
}

#[test]
fn broken_json_is_a_json_error_naming_the_file() {
    let dir: TempDir = edited("1/laps.json", |text| text[..text.len() / 2].to_string());
    let result = CachedSession::load(dir.path(), 9135, 1);
    let Err(OpenF1Error::Json { path, .. }) = result else {
        panic!("expected a json error, got {result:?}");
    };
    assert!(path.ends_with("1/laps.json"), "{}", path.display());
}

#[test]
fn an_empty_session_list_is_missing_session() {
    // OpenF1 answers [] for a session key it doesn't know
    let dir: TempDir = edited("session.json", |_| "[]".to_string());
    assert!(matches!(
        CachedSession::load(dir.path(), 9135, 1),
        Err(OpenF1Error::MissingSession(9135))
    ));
}

#[test]
fn a_bad_date_is_bad_date() {
    let dir: TempDir = edited("1/car_data.json", |text| {
        text.replacen("2023-07-28T15:43:07.436000+00:00", "yesterday", 1)
    });
    let result = CachedSession::load(dir.path(), 9135, 1);
    assert!(
        matches!(&result, Err(OpenF1Error::BadDate(date)) if date == "yesterday"),
        "{result:?}"
    );
}
