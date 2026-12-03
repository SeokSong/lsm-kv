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

// ---------- F1 keys (md/OPENF1.md "Keys", DESIGN.md section 6): Claude's tests for step 5 ----------

#[test]
fn f1_namespaces() {
    assert_eq!(F1_TELEMETRY, 0x01);
    assert_eq!(F1_POSITION, 0x02);
    assert_eq!(F1_SESSION, 0x03);
    assert_eq!(F1_DRIVER, 0x04);
}

#[test]
fn f1_chunk_key_bytes() {
    // Spa 2023 qualifying (9135 = 0x23AF), Verstappen (1), lap 21, sector 2, chunk 0
    let key: Vec<u8> = f1_chunk_key(F1_TELEMETRY, 9135, 1, 21, 2, 0);
    assert_eq!(
        key,
        vec![
            0x01, // namespace
            0x00, 0x00, 0x23, 0xAF, // session, big endian
            0x00, 0x01, // driver number, 2 bytes
            0x00, 0x15, // lap 21
            0x02, // sector
            0x00, 0x00, // chunk
        ]
    );
    assert_eq!(key.len(), 12);
}

#[test]
fn f1_position_key_differs_only_in_the_namespace() {
    let telemetry: Vec<u8> = f1_chunk_key(F1_TELEMETRY, 9135, 44, 3, 1, 300);
    let position: Vec<u8> = f1_chunk_key(F1_POSITION, 9135, 44, 3, 1, 300);
    assert_eq!(position[0], 0x02);
    assert_eq!(telemetry[1..], position[1..]);
    assert_eq!(&telemetry[10..], &[0x01, 0x2C]); // chunk 300
}

#[test]
fn f1_session_and_driver_keys() {
    assert_eq!(f1_session_key(9135), vec![0x03, 0x00, 0x00, 0x23, 0xAF]);
    assert_eq!(
        f1_driver_key(9135, 1),
        vec![0x04, 0x00, 0x00, 0x23, 0xAF, 0x00, 0x01]
    );
    assert_eq!(
        f1_driver_key(9135, 44),
        vec![0x04, 0x00, 0x00, 0x23, 0xAF, 0x00, 0x2C]
    );
}

#[test]
fn f1_keys_sort_by_driver_then_lap_then_sector_then_chunk() {
    let key = |driver: u16, lap: u16, sector: u8, chunk: u16| {
        f1_chunk_key(F1_TELEMETRY, 9135, driver, lap, sector, chunk)
    };
    let in_order: Vec<Vec<u8>> = vec![
        key(1, 2, 3, 9),
        key(1, 3, 1, 0),
        key(1, 3, 1, 256),
        key(1, 3, 2, 0),
        key(1, 256, 1, 0),
        key(16, 1, 1, 0),
        key(256, 1, 1, 0), // big endian: driver 256 after driver 16
    ];
    for pair in in_order.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{:?} should sort before {:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn f1_data_sorts_before_all_sim_data() {
    // the namespaces keep the sources apart: the largest F1 key is below the smallest sim key
    assert!(f1_driver_key(u32::MAX, u16::MAX) < chunk_key(SIM_TELEMETRY, 0, 0, 0, 0, 0));
    // and inside F1: telemetry, position, session, driver
    assert!(
        f1_chunk_key(
            F1_TELEMETRY,
            u32::MAX,
            u16::MAX,
            u16::MAX,
            u8::MAX,
            u16::MAX
        ) < f1_chunk_key(F1_POSITION, 0, 0, 0, 0, 0)
    );
    assert!(
        f1_chunk_key(F1_POSITION, u32::MAX, u16::MAX, u16::MAX, u8::MAX, u16::MAX)
            < f1_session_key(0)
    );
    assert!(f1_session_key(u32::MAX) < f1_driver_key(0, 0));
}

#[test]
fn two_drivers_of_a_session_never_overlap() {
    // why a second driver's import isn't refused (md/OPENF1.md "Keys"): every key of driver 1
    // sorts before every key of driver 16, in each namespace
    for namespace in [F1_TELEMETRY, F1_POSITION] {
        let last_of_1: Vec<u8> = f1_chunk_key(namespace, 9135, 1, u16::MAX, u8::MAX, u16::MAX);
        let first_of_16: Vec<u8> = f1_chunk_key(namespace, 9135, 16, 0, 0, 0);
        assert!(last_of_1 < first_of_16);
    }
    assert!(f1_driver_key(9135, 1) < f1_driver_key(9135, 16));
}

#[test]
fn f1_lap_range_holds_every_key_of_the_lap_and_nothing_else() {
    let (start, end): (Vec<u8>, Vec<u8>) = f1_lap_range(F1_TELEMETRY, 9135, 1, 21);
    let inside = |key: &Vec<u8>| *key >= start && *key < end;

    assert!(inside(&f1_chunk_key(F1_TELEMETRY, 9135, 1, 21, 0, 0)));
    assert!(inside(&f1_chunk_key(F1_TELEMETRY, 9135, 1, 21, 3, 0)));
    assert!(inside(&f1_chunk_key(
        F1_TELEMETRY,
        9135,
        1,
        21,
        u8::MAX,
        u16::MAX
    )));

    assert!(!inside(&f1_chunk_key(
        F1_TELEMETRY,
        9135,
        1,
        20,
        u8::MAX,
        u16::MAX
    )));
    assert!(!inside(&f1_chunk_key(F1_TELEMETRY, 9135, 1, 22, 0, 0)));
    assert!(!inside(&f1_chunk_key(F1_TELEMETRY, 9135, 16, 21, 1, 0)));
    assert!(!inside(&f1_chunk_key(F1_TELEMETRY, 9141, 1, 21, 1, 0)));
    assert!(!inside(&f1_chunk_key(F1_POSITION, 9135, 1, 21, 1, 0)));
}

#[test]
fn f1_lap_range_of_the_last_possible_lap_does_not_overflow() {
    let (start, end): (Vec<u8>, Vec<u8>) = f1_lap_range(F1_TELEMETRY, 9135, 1, u16::MAX);
    assert!(start < end);
    let last: Vec<u8> = f1_chunk_key(F1_TELEMETRY, 9135, 1, u16::MAX, u8::MAX, u16::MAX);
    assert!(last >= start && last < end);
    assert!(f1_chunk_key(F1_TELEMETRY, 9135, 2, 0, 0, 0) >= end);
}
