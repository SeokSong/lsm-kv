// written by Claude from md/IMPORT.md "Session metadata (0x07)": the code in metadata.rs has to pass these
use super::*;
use lsm_kv::wal::MAX_VALUE_LEN;

fn complete_lap(number: u16) -> LapMeta {
    LapMeta {
        number,
        complete: true,
        pit_lap: false,
        lap_time: Some(124.773),
        key_sector_times: Some(vec![35.221, 57.923, 31.629]),
        iracing_split_times: Some(vec![34.366, 30.042, 28.571, 31.794]),
        start_time: Some(152.317),
    }
}

fn incomplete_lap(number: u16) -> LapMeta {
    LapMeta {
        number,
        complete: false,
        pit_lap: true,
        lap_time: None,
        key_sector_times: None,
        iracing_split_times: None,
        start_time: None,
    }
}

fn session(laps: Vec<LapMeta>) -> SessionMeta {
    SessionMeta {
        version: VERSION,
        source: "iracing".to_string(),
        session_id: 1_794_869_519,
        driver_id: 123_456,
        driver_name: "Me: The Driver".to_string(),
        track_id: 523,
        track_name: "spa 2024 up".to_string(),
        track_display_name: "Circuit de Spa-Francorchamps".to_string(),
        track_config: "Grand Prix".to_string(),
        track_length_m: 6929.3,
        car: "Mercedes-AMG W13 E Performance".to_string(),
        car_id: 123,
        tick_rate: 60,
        key_sector_source: "f1".to_string(),
        key_sector_lines: vec![0.3231, 0.7244],
        iracing_splits: vec![0.313076, 0.522864, 0.723114],
        laps,
    }
}

fn text(meta: &SessionMeta) -> String {
    String::from_utf8(meta.encode().unwrap()).unwrap()
}

#[test]
fn version_is_1() {
    assert_eq!(VERSION, 1);
}

#[test]
fn encode_then_decode_gives_the_same_session() {
    let meta: SessionMeta = session(vec![incomplete_lap(0), complete_lap(1), complete_lap(2)]);
    let bytes: Vec<u8> = meta.encode().unwrap();
    assert_eq!(SessionMeta::decode(&bytes).unwrap(), meta);
}

#[test]
fn a_session_with_no_laps_round_trips() {
    // the import refuses a file with no laps, but decode shouldn't care
    let meta: SessionMeta = session(vec![]);
    assert_eq!(SessionMeta::decode(&meta.encode().unwrap()).unwrap(), meta);
}

#[test]
fn the_text_is_plain_toml_like_the_design() {
    let toml: String = text(&session(vec![complete_lap(2)]));
    assert!(toml.contains("version = 1"), "{toml}");
    assert!(toml.contains("source = \"iracing\""), "{toml}");
    assert!(toml.contains("session_id = 1794869519"), "{toml}");
    assert!(toml.contains("[[laps]]"), "{toml}");
    assert!(toml.contains("lap_time = 124.773"), "{toml}");
}

#[test]
fn an_incomplete_lap_has_no_time_lines() {
    // None is left out of the text (skip_serializing_if), not written as something empty
    let toml: String = text(&session(vec![incomplete_lap(0)]));
    assert!(toml.contains("complete = false"), "{toml}");
    assert!(!toml.contains("lap_time"), "{toml}");
    assert!(!toml.contains("key_sector_times"), "{toml}");
    assert!(!toml.contains("iracing_split_times"), "{toml}");
    assert!(!toml.contains("start_time"), "{toml}");
}

#[test]
fn the_example_in_import_md_decodes() {
    // pasted from md/IMPORT.md: if this breaks, the doc or the field names are wrong
    let example: &str = r#"
version = 1
source = "iracing"
session_id = 1794869519
driver_id = 123456
driver_name = "..."
track_id = 523
track_name = "spa 2024 up"
track_display_name = "Circuit de Spa-Francorchamps"
track_config = "Grand Prix"
track_length_m = 6929.3
car = "Mercedes-AMG W13 E Performance"
car_id = 123
tick_rate = 60
key_sector_source = "f1"          # or "iracing"
key_sector_lines = [0.3231, 0.7244]
iracing_splits = [0.313076, 0.522864, 0.723114]

[[laps]]
number = 2
complete = true
pit_lap = false
lap_time = 124.773                 # complete laps only
key_sector_times = [35.221, 57.923, 31.629]
iracing_split_times = [34.366, 30.042, 28.571, 31.794]
start_time = 152.317               # session seconds at the line
"#;
    let meta: SessionMeta = SessionMeta::decode(example.as_bytes()).unwrap();
    let mut expected: SessionMeta = session(vec![complete_lap(2)]);
    expected.driver_name = "...".to_string();
    assert_eq!(meta, expected);
}

#[test]
fn decode_refuses_a_version_it_does_not_know() {
    let toml: String = text(&session(vec![complete_lap(1)])).replace("version = 1", "version = 2");
    assert!(matches!(
        SessionMeta::decode(toml.as_bytes()),
        Err(MetadataError::UnknownVersion(2))
    ));
}

#[test]
fn decode_refuses_bytes_that_are_not_text() {
    assert!(matches!(
        SessionMeta::decode(&[0xFF, 0xFE, 0x00]),
        Err(MetadataError::NotUtf8)
    ));
}

#[test]
fn decode_refuses_text_that_is_not_the_metadata() {
    assert!(matches!(
        SessionMeta::decode(b"this is not toml ["),
        Err(MetadataError::Toml(_))
    ));
    // valid toml, but fields are missing
    assert!(matches!(
        SessionMeta::decode(b"version = 1\nsource = \"iracing\""),
        Err(MetadataError::Toml(_))
    ));
}

#[test]
fn a_hundred_laps_fit_in_one_value() {
    // worst case: every time printed with all 17 digits. one store value is at most 64 KiB
    let long = |value: f64| value + 1.0 / 3.0;
    let laps: Vec<LapMeta> = (0..100)
        .map(|number| LapMeta {
            number,
            complete: true,
            pit_lap: false,
            lap_time: Some(long(124.0)),
            key_sector_times: Some(vec![long(35.0), long(57.0), long(31.0)]),
            iracing_split_times: Some(vec![long(34.0), long(30.0), long(28.0), long(31.0)]),
            start_time: Some(long(3600.0)),
        })
        .collect();
    let bytes: Vec<u8> = session(laps).encode().unwrap();
    assert!(bytes.len() < MAX_VALUE_LEN, "{} bytes", bytes.len());
}
