// written by Claude from md/IMPORT.md "Channels": the code in columns.rs has to pass these
use super::*;
use crate::chunk::{
    ALT, BRAKE, BRAKE_CAR, CLUTCH, CLUTCH_CAR, Chunk, ColumnData, ColumnType, DRS, GEAR, LAP_DIST,
    LAP_DIST_PCT, LAT, LON, RPM, SPEED, STEERING, THROTTLE, THROTTLE_CAR, TIME, max_rows,
};
use crate::import::cut::Piece;

// n rows where every column has its own values, so a swapped column shows up
fn fake(n: usize, drs: bool) -> Columns {
    let each =
        |base: f64, step: f64| -> Vec<f64> { (0..n).map(|row| base + row as f64 * step).collect() };
    Columns {
        time: (0..n).map(|row| 1000.0 + row as f64 / 60.0).collect(),
        lap_dist: each(100.0, 1.5),
        lap_dist_pct: each(0.01, 0.0002),
        speed: each(50.0, 0.25),
        throttle: each(0.10, 0.001),
        brake: each(0.20, 0.001),
        clutch: each(0.30, 0.001),
        throttle_car: each(0.40, 0.001),
        brake_car: each(0.50, 0.001),
        clutch_car: each(0.60, 0.001),
        steering: each(-0.5, 0.01),
        gear: (0..n).map(|row| (row % 8) as i32 - 1).collect(),
        rpm: each(6000.0, 10.0),
        drs: if drs {
            Some((0..n).map(|row| (row % 4) as i32).collect())
        } else {
            None
        },
        lat: each(50.437_123_456_789, 0.000_001),
        lon: each(5.971_987_654_321, 0.000_001),
        alt: each(400.0, 0.1),
    }
}

fn piece(rows: Vec<usize>) -> Piece {
    Piece {
        sector: 1,
        chunk: 0,
        rows,
    }
}

fn f32s(chunk: &Chunk, id: u16) -> Vec<f32> {
    match chunk.column(id) {
        Some(ColumnData::F32(values)) => values.clone(),
        other => panic!("column {id} should be f32, got {other:?}"),
    }
}

fn f64s(chunk: &Chunk, id: u16) -> Vec<f64> {
    match chunk.column(id) {
        Some(ColumnData::F64(values)) => values.clone(),
        other => panic!("column {id} should be f64, got {other:?}"),
    }
}

fn ids(chunk: &Chunk) -> Vec<u16> {
    let mut ids: Vec<u16> = chunk.columns().iter().map(|column| column.id).collect();
    ids.sort();
    ids
}

#[test]
fn telemetry_has_every_channel_and_no_drs_when_the_file_has_none() {
    let chunk: Chunk = telemetry_chunk(&fake(10, false), &piece(vec![0, 1, 2])).unwrap();
    assert_eq!(
        ids(&chunk),
        vec![
            TIME,
            LAP_DIST,
            LAP_DIST_PCT,
            SPEED,
            THROTTLE,
            BRAKE,
            STEERING,
            GEAR,
            RPM,
            CLUTCH,
            THROTTLE_CAR,
            BRAKE_CAR,
            CLUTCH_CAR
        ]
    );
}

#[test]
fn telemetry_has_drs_when_the_file_has_it() {
    let columns: Columns = fake(10, true);
    let chunk: Chunk = telemetry_chunk(&columns, &piece(vec![4, 5, 6])).unwrap();
    assert!(ids(&chunk).contains(&DRS));
    assert_eq!(chunk.column(DRS), Some(&ColumnData::U8(vec![0, 1, 2])));
}

#[test]
fn time_is_microseconds_from_the_first_row_of_the_piece() {
    // rows 2, 3, 4: 1000 + 2/60, + 3/60, + 4/60 seconds
    let chunk: Chunk = telemetry_chunk(&fake(10, false), &piece(vec![2, 3, 4])).unwrap();
    assert_eq!(chunk.start_us(), 1_000_033_333);
    // rounded, not cut off: row 4 is 1_000_066_666.7 us, so 33_334 and not 33_333
    assert_eq!(chunk.time(), &[0, 16_667, 33_334]);
}

#[test]
fn only_the_rows_of_the_piece_are_taken() {
    let columns: Columns = fake(10, false);
    let chunk: Chunk = telemetry_chunk(&columns, &piece(vec![7, 8])).unwrap();
    assert_eq!(chunk.row_count(), 2);
    assert_eq!(
        f32s(&chunk, SPEED),
        vec![columns.speed[7] as f32, columns.speed[8] as f32]
    );
    assert_eq!(
        f32s(&chunk, LAP_DIST),
        vec![columns.lap_dist[7] as f32, columns.lap_dist[8] as f32]
    );
}

#[test]
fn every_f32_channel_comes_from_its_own_column() {
    let c: Columns = fake(10, false);
    let chunk: Chunk = telemetry_chunk(&c, &piece(vec![3])).unwrap();
    let at = |values: &Vec<f64>| vec![values[3] as f32];
    assert_eq!(f32s(&chunk, LAP_DIST), at(&c.lap_dist));
    assert_eq!(f32s(&chunk, LAP_DIST_PCT), at(&c.lap_dist_pct));
    assert_eq!(f32s(&chunk, SPEED), at(&c.speed));
    // the driver's pedal and what the car got are different columns (I3)
    assert_eq!(f32s(&chunk, THROTTLE), at(&c.throttle));
    assert_eq!(f32s(&chunk, BRAKE), at(&c.brake));
    assert_eq!(f32s(&chunk, THROTTLE_CAR), at(&c.throttle_car));
    assert_eq!(f32s(&chunk, BRAKE_CAR), at(&c.brake_car));
    assert_eq!(f32s(&chunk, STEERING), at(&c.steering));
    assert_eq!(f32s(&chunk, RPM), at(&c.rpm));
}

#[test]
fn clutch_is_flipped_so_1_is_pressed() {
    // iRacing: 1 = released, 0 = pressed. stored: 0 = released, 1 = pressed (I4)
    let mut c: Columns = fake(3, false);
    c.clutch = vec![1.0, 0.0, 0.25];
    c.clutch_car = vec![1.0, 0.0, 0.75];
    let chunk: Chunk = telemetry_chunk(&c, &piece(vec![0, 1, 2])).unwrap();
    assert_eq!(f32s(&chunk, CLUTCH), vec![0.0, 1.0, 0.75]);
    assert_eq!(f32s(&chunk, CLUTCH_CAR), vec![0.0, 1.0, 0.25]);
}

#[test]
fn gear_is_i8_with_reverse_and_neutral() {
    // fake gears go -1, 0, 1, ...
    let chunk: Chunk = telemetry_chunk(&fake(10, false), &piece(vec![0, 1, 2, 3])).unwrap();
    assert_eq!(chunk.column(GEAR), Some(&ColumnData::I8(vec![-1, 0, 1, 2])));
}

#[test]
fn position_has_time_lat_lon_alt_and_keeps_lat_lon_as_f64() {
    let c: Columns = fake(10, false);
    let chunk: Chunk = position_chunk(&c, &piece(vec![5, 6])).unwrap();
    assert_eq!(ids(&chunk), vec![TIME, LAT, LON, ALT]);
    // exact, not rounded through f32 (catalog: f32 is ~0.5 m off at Spa)
    assert_eq!(f64s(&chunk, LAT), vec![c.lat[5], c.lat[6]]);
    assert_eq!(f64s(&chunk, LON), vec![c.lon[5], c.lon[6]]);
    assert_eq!(f32s(&chunk, ALT), vec![c.alt[5] as f32, c.alt[6] as f32]);
}

#[test]
fn position_and_telemetry_of_a_piece_share_the_same_times() {
    let c: Columns = fake(10, false);
    let rows: Piece = piece(vec![2, 3, 4, 5]);
    let telemetry: Chunk = telemetry_chunk(&c, &rows).unwrap();
    let position: Chunk = position_chunk(&c, &rows).unwrap();
    assert_eq!(telemetry.start_us(), position.start_us());
    assert_eq!(telemetry.time(), position.time());
}

#[test]
fn a_piece_of_max_rows_fits_in_one_chunk() {
    // the cut uses max_rows of the telemetry types, so a full piece has to build and encode
    let c: Columns = fake(600, true);
    let types: Vec<ColumnType> = telemetry_chunk(&c, &piece(vec![0]))
        .unwrap()
        .columns()
        .iter()
        .map(|column| column.data.column_type())
        .collect();
    let full: Piece = piece((0..max_rows(&types)).collect());

    let telemetry: Chunk = telemetry_chunk(&c, &full).unwrap();
    let position: Chunk = position_chunk(&c, &full).unwrap();
    assert_eq!(telemetry.row_count(), full.rows.len());
    assert_eq!(Chunk::decode(&telemetry.encode()).unwrap(), telemetry);
    assert_eq!(Chunk::decode(&position.encode()).unwrap(), position);
}

#[test]
fn telemetry_types_match_the_telemetry_chunk() {
    // the cut sizes pieces with max_rows(telemetry_types): it has to list what telemetry_chunk builds
    for drs in [false, true] {
        let c: Columns = fake(10, drs);
        let chunk: Chunk = telemetry_chunk(&c, &piece(vec![0])).unwrap();
        let mut built: Vec<ColumnType> = chunk
            .columns()
            .iter()
            .map(|column| column.data.column_type())
            .collect();
        let mut listed: Vec<ColumnType> = telemetry_types(&c);
        // order doesn't matter, the count of each type does
        let order = |t: &ColumnType| t.byte();
        built.sort_by_key(order);
        listed.sort_by_key(order);
        assert_eq!(listed, built, "drs {drs}");
    }
}
