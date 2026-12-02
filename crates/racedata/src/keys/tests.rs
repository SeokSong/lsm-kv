// written by Claude from md/IMPORT.md and DESIGN.md section 6: the code in keys.rs has to pass these
use super::*;

#[test]
fn namespaces() {
    assert_eq!(SIM_TELEMETRY, 0x05);
    assert_eq!(SIM_POSITION, 0x06);
    assert_eq!(SIM_SESSION, 0x07);
}

#[test]
fn chunk_key_matches_the_design_example() {
    // DESIGN.md: the W13 Spa session (started 2026-11-16 22:51:59 UTC = 1794869519),
    // driver 123456, lap 2, sector 3, chunk 0
    let key: Vec<u8> = chunk_key(SIM_TELEMETRY, 1_794_869_519, 123_456, 2, 3, 0);
    assert_eq!(
        key,
        vec![
            0x05, // namespace
            0x6A, 0xFB, 0x89, 0x0F, // session, big endian
            0x00, 0x01, 0xE2, 0x40, // driver
            0x00, 0x02, // lap
            0x03, // sector
            0x00, 0x00, // chunk
        ]
    );
    assert_eq!(key.len(), 14);
}

#[test]
fn position_key_differs_only_in_the_namespace() {
    let telemetry: Vec<u8> = chunk_key(SIM_TELEMETRY, 7, 8, 9, 2, 300);
    let position: Vec<u8> = chunk_key(SIM_POSITION, 7, 8, 9, 2, 300);
    assert_eq!(position[0], 0x06);
    assert_eq!(telemetry[1..], position[1..]);
    // big endian chunk: 300 = 0x012C
    assert_eq!(&telemetry[12..], &[0x01, 0x2C]);
}

#[test]
fn session_key_is_namespace_session_driver() {
    assert_eq!(
        session_key(1_794_869_519, 123_456),
        vec![0x07, 0x6A, 0xFB, 0x89, 0x0F, 0x00, 0x01, 0xE2, 0x40]
    );
}

#[test]
fn keys_sort_by_lap_then_sector_then_chunk() {
    // the order the import writes them in, and the order the bulk load requires
    let key = |lap: u16, sector: u8, chunk: u16| chunk_key(SIM_TELEMETRY, 1, 2, lap, sector, chunk);
    let in_order: Vec<Vec<u8>> = vec![
        key(0, 3, 9),
        key(1, 1, 0),
        key(1, 1, 1),
        key(1, 1, 256), // big endian: 256 sorts after 1, little endian wouldn't
        key(1, 2, 0),
        key(1, 3, 600),
        key(2, 1, 0),
        key(256, 1, 0),
    ];
    for pair in in_order.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{:?} should sort before {:?}",
            pair[0],
            pair[1]
        );
    }
    // every telemetry key sorts before every position key, which sort before the metadata
    assert!(key(u16::MAX, u8::MAX, u16::MAX) < chunk_key(SIM_POSITION, 0, 0, 0, 0, 0));
    assert!(
        chunk_key(
            SIM_POSITION,
            u32::MAX,
            u32::MAX,
            u16::MAX,
            u8::MAX,
            u16::MAX
        ) < session_key(0, 0)
    );
}

#[test]
fn lap_range_holds_every_key_of_the_lap_and_nothing_else() {
    let (start, end): (Vec<u8>, Vec<u8>) = lap_range(SIM_TELEMETRY, 10, 20, 5);
    let inside = |key: &Vec<u8>| *key >= start && *key < end;

    // the whole lap: first and last possible key
    assert!(inside(&chunk_key(SIM_TELEMETRY, 10, 20, 5, 0, 0)));
    assert!(inside(&chunk_key(SIM_TELEMETRY, 10, 20, 5, 1, 0)));
    assert!(inside(&chunk_key(
        SIM_TELEMETRY,
        10,
        20,
        5,
        u8::MAX,
        u16::MAX
    )));

    // not the neighbours: other laps, other drivers, other sessions, the position stream
    assert!(!inside(&chunk_key(
        SIM_TELEMETRY,
        10,
        20,
        4,
        u8::MAX,
        u16::MAX
    )));
    assert!(!inside(&chunk_key(SIM_TELEMETRY, 10, 20, 6, 0, 0)));
    assert!(!inside(&chunk_key(SIM_TELEMETRY, 10, 21, 5, 1, 0)));
    assert!(!inside(&chunk_key(SIM_TELEMETRY, 11, 20, 5, 1, 0)));
    assert!(!inside(&chunk_key(SIM_POSITION, 10, 20, 5, 1, 0)));
}

#[test]
fn lap_range_of_the_last_possible_lap_does_not_overflow() {
    let (start, end): (Vec<u8>, Vec<u8>) = lap_range(SIM_TELEMETRY, 10, 20, u16::MAX);
    assert!(start < end);
    let last: Vec<u8> = chunk_key(SIM_TELEMETRY, 10, 20, u16::MAX, u8::MAX, u16::MAX);
    assert!(last >= start && last < end);
    // and still nothing of the next driver
    assert!(chunk_key(SIM_TELEMETRY, 10, 21, 0, 0, 0) >= end);
}
