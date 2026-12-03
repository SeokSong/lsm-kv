// written by Claude from md/OPENF1.md "Keys" (the 0x03 / 0x04 values): the code in metadata.rs
// has to pass these. the saved session: Verstappen, Spa 2023 qualifying, laps 12 (pit out), 13, 21
use super::*;
use crate::openf1::laps::split_laps;
use crate::track::by_openf1_circuit;
use std::path::Path;

fn session() -> CachedSession {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    CachedSession::load(&root, 9135, 1).unwrap()
}

fn spa() -> Track {
    by_openf1_circuit(7).unwrap()
}

fn session_meta() -> F1SessionMeta {
    F1SessionMeta::new(&session(), &spa(), 7004.0)
}

fn driver_meta(cut: SectorCut) -> F1DriverMeta {
    let session: CachedSession = session();
    F1DriverMeta::new(&session, &split_laps(&session), cut)
}

fn lap(meta: &F1DriverMeta, number: u16) -> &LapMeta {
    meta.laps.iter().find(|lap| lap.number == number).unwrap()
}

// ---------- 0x03: the session ----------

#[test]
fn version_is_1() {
    assert_eq!(VERSION, 1);
}

#[test]
fn session_metadata_from_openf1_and_the_track_table() {
    let meta: F1SessionMeta = session_meta();
    assert_eq!(meta.version, VERSION);
    assert_eq!(meta.source, "openf1");
    assert_eq!(meta.session_key, 9135);
    assert_eq!(meta.session_name, "Qualifying");
    assert_eq!(meta.session_type, "Qualifying");
    assert_eq!(meta.date_start, "2023-07-28T15:00:00+00:00");
    assert_eq!(meta.year, 2023);
    assert_eq!(meta.circuit_key, 7);
    assert_eq!(meta.circuit_short_name, "Spa-Francorchamps");
    // from the track table: what the keys' sectors mean, and the length lap_dist is scaled to
    assert_eq!(meta.track_name, "Circuit de Spa-Francorchamps, Grand Prix");
    assert_eq!(meta.key_sector_lines, vec![0.3231, 0.7244]);
    assert_eq!(meta.lap_length_m, 7004.0);
}

#[test]
fn session_metadata_round_trips() {
    let meta: F1SessionMeta = session_meta();
    assert_eq!(
        F1SessionMeta::decode(&meta.encode().unwrap()).unwrap(),
        meta
    );
}

// ---------- 0x04: the driver and his laps ----------

#[test]
fn driver_metadata() {
    let meta: F1DriverMeta = driver_meta(SectorCut::Official);
    assert_eq!(meta.version, VERSION);
    assert_eq!(meta.source, "openf1");
    assert_eq!(meta.session_key, 9135);
    assert_eq!(meta.driver_number, 1);
    assert_eq!(meta.full_name, "Max VERSTAPPEN");
    assert_eq!(meta.name_acronym, "VER");
    assert_eq!(meta.team_name.as_deref(), Some("Red Bull Racing"));
}

#[test]
fn the_cut_used_is_written_down() {
    assert_eq!(driver_meta(SectorCut::Official).sector_cut, "official");
    assert_eq!(driver_meta(SectorCut::Lines).sector_cut, "lines");
    assert_eq!(cut_name(SectorCut::Lines), "lines");
    assert_eq!(cut_name(SectorCut::Official), "official");
}

#[test]
fn every_lap_is_listed() {
    let numbers: Vec<u16> = driver_meta(SectorCut::Lines)
        .laps
        .iter()
        .map(|lap| lap.number)
        .collect();
    assert_eq!(numbers, vec![12, 13, 21]);
}

#[test]
fn a_complete_lap_has_its_official_times_whichever_cut() {
    // the cut only decides where chunks are split: sector times are always F1's own timing
    for cut in [SectorCut::Lines, SectorCut::Official] {
        let meta: F1DriverMeta = driver_meta(cut);
        let pole: &LapMeta = lap(&meta, 21);
        assert!(pole.complete);
        assert!(!pole.pit_lap);
        assert_eq!(pole.lap_time, Some(106.168));
        assert_eq!(pole.key_sector_times, Some(vec![31.204, 45.697, 29.267]));
        // OpenF1 has no iRacing splits
        assert_eq!(pole.iracing_split_times, None);
    }
}

#[test]
fn a_pit_out_lap_is_flagged_with_no_times() {
    // like an incomplete sim lap: no lap or sector times
    let meta: F1DriverMeta = driver_meta(SectorCut::Official);
    let pit_out: &LapMeta = lap(&meta, 12);
    assert!(pit_out.pit_lap);
    assert!(!pit_out.complete);
    assert_eq!(pit_out.lap_time, None);
    assert_eq!(pit_out.key_sector_times, None);
}

#[test]
fn start_time_is_seconds_since_the_session_start() {
    // lap 21 started 16:14:44.730, the session 15:00:00: 1 h 14 min 44.730 s in
    let meta: F1DriverMeta = driver_meta(SectorCut::Lines);
    let start: f64 = lap(&meta, 21).start_time.unwrap();
    assert!((start - 4484.730).abs() < 1e-6, "{start}");
}

#[test]
fn driver_metadata_round_trips() {
    for cut in [SectorCut::Lines, SectorCut::Official] {
        let meta: F1DriverMeta = driver_meta(cut);
        assert_eq!(F1DriverMeta::decode(&meta.encode().unwrap()).unwrap(), meta);
    }
}

#[test]
fn the_text_is_readable_toml() {
    let text: String = String::from_utf8(driver_meta(SectorCut::Lines).encode().unwrap()).unwrap();
    assert!(text.contains("source = \"openf1\""), "{text}");
    assert!(text.contains("sector_cut = \"lines\""), "{text}");
    assert!(text.contains("full_name = \"Max VERSTAPPEN\""), "{text}");
    assert!(text.contains("[[laps]]"), "{text}");
    // no iRacing splits written for F1 laps
    assert!(!text.contains("iracing_split_times"), "{text}");
}

#[test]
fn decode_refuses_a_version_it_does_not_know() {
    let session: String = String::from_utf8(session_meta().encode().unwrap())
        .unwrap()
        .replace("version = 1", "version = 2");
    assert!(matches!(
        F1SessionMeta::decode(session.as_bytes()),
        Err(MetadataError::UnknownVersion(2))
    ));
    let driver: String = String::from_utf8(driver_meta(SectorCut::Lines).encode().unwrap())
        .unwrap()
        .replace("version = 1", "version = 2");
    assert!(matches!(
        F1DriverMeta::decode(driver.as_bytes()),
        Err(MetadataError::UnknownVersion(2))
    ));
}

#[test]
fn decode_refuses_bytes_that_are_not_the_metadata() {
    assert!(matches!(
        F1SessionMeta::decode(&[0xFF, 0xFE]),
        Err(MetadataError::NotUtf8)
    ));
    assert!(matches!(
        F1DriverMeta::decode(b"version = 1"),
        Err(MetadataError::Toml(_))
    ));
    // a session value isn't a driver value
    let session: Vec<u8> = session_meta().encode().unwrap();
    assert!(matches!(
        F1DriverMeta::decode(&session),
        Err(MetadataError::Toml(_))
    ));
}
