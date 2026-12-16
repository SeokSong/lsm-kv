// written by Claude from md/OPENF1.md "Channels", "Sectors": the code in chunks.rs has to pass
// these. the saved session: Verstappen, Spa 2023 qualifying, laps 12 (pit out), 13, 21 (pole)
use super::*;
use crate::chunk::{STEERING, max_rows};
use crate::openf1::laps::{sector_starts, split_laps};
use std::path::Path;

const SPA: [f64; 2] = [0.3231, 0.7244];
const SPA_LENGTH_M: f64 = 7004.0;

fn session() -> CachedSession {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    CachedSession::load(&root, 9135, 1).unwrap()
}

fn pole(session: &CachedSession) -> F1Lap {
    split_laps(session)
        .into_iter()
        .find(|lap| lap.number == 21)
        .unwrap()
}

fn f32s(chunk: &Chunk, id: u16) -> Vec<f32> {
    match chunk.column(id) {
        Some(ColumnData::F32(values)) => values.clone(),
        other => panic!("column {id} should be f32, got {other:?}"),
    }
}

fn ids(chunk: &Chunk) -> Vec<u16> {
    let mut ids: Vec<u16> = chunk.columns().iter().map(|column| column.id).collect();
    ids.sort();
    ids
}

// ---------- the rows of a sector ----------

#[test]
fn a_laps_sectors_split_its_rows_with_none_lost_or_doubled() {
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    {
        let starts: Vec<i64> = sector_starts(&lap, &session.car_us, &SPA);
        let sectors: Vec<Range<usize>> = (1..=3)
            .map(|sector| sector_rows(&session.car_us, lap.car_rows.clone(), &starts, sector))
            .collect();
        // back to back, covering the lap
        assert_eq!(sectors[0].start, lap.car_rows.start);
        assert_eq!(sectors[0].end, sectors[1].start);
        assert_eq!(sectors[1].end, sectors[2].start);
        assert_eq!(sectors[2].end, lap.car_rows.end);
        // every row where sector_of says
        for (n, rows) in sectors.iter().enumerate() {
            for row in rows.clone() {
                assert_eq!(
                    sector_of(session.car_us[row], &starts) as usize,
                    n + 1,
                    "row {row}"
                );
            }
        }
    }
}

#[test]
fn location_rows_split_by_the_same_times() {
    // position samples are at other moments than car samples: cut by the same sector starts
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let starts: Vec<i64> = sector_starts(&lap, &session.car_us, &SPA);
    let total: usize = (1..=3)
        .map(|sector| {
            sector_rows(
                &session.location_us,
                lap.location_rows.clone(),
                &starts,
                sector,
            )
            .len()
        })
        .sum();
    assert_eq!(total, lap.location_rows.len());
    let s2: Range<usize> = sector_rows(&session.location_us, lap.location_rows.clone(), &starts, 2);
    assert!(session.location_us[s2.start] >= starts[0]);
    assert!(session.location_us[s2.start - 1] < starts[0]);
}

#[test]
fn a_sector_never_reached_has_no_rows() {
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let starts: Vec<i64> = vec![lap.end_us, lap.end_us]; // S2 and S3 never start
    assert_eq!(
        sector_rows(&session.car_us, lap.car_rows.clone(), &starts, 1),
        lap.car_rows.clone()
    );
    assert!(sector_rows(&session.car_us, lap.car_rows.clone(), &starts, 2).is_empty());
    assert!(sector_rows(&session.car_us, lap.car_rows.clone(), &starts, 3).is_empty());
}

// ---------- splitting into chunks ----------

#[test]
fn split_cuts_long_runs_at_max_rows() {
    assert_eq!(split(100..1400, 512), vec![100..612, 612..1124, 1124..1400]);
    assert_eq!(split(0..512, 512), vec![0..512]);
    assert_eq!(split(5..6, 512), vec![5..6]);
    assert!(split(7..7, 512).is_empty());
}

#[test]
fn an_openf1_sector_is_one_chunk() {
    // ~3.8 Hz: the longest sector of the saved laps is far under max_rows
    let session: CachedSession = session();
    for lap in split_laps(&session) {
        let starts: Vec<i64> = sector_starts(&lap, &session.car_us, &SPA);
        for sector in 1..=3 {
            let rows: Range<usize> =
                sector_rows(&session.car_us, lap.car_rows.clone(), &starts, sector);
            assert!(
                rows.len() < 512,
                "lap {} sector {sector}: {}",
                lap.number,
                rows.len()
            );
        }
    }
}

// ---------- the telemetry chunk ----------

#[test]
fn telemetry_has_the_openf1_channels_and_nothing_it_does_not_send() {
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let chunk: Chunk = telemetry_chunk(
        &session,
        &lap,
        lap.car_rows.start..lap.car_rows.start + 10,
        SPA_LENGTH_M,
    )
    .unwrap();
    assert_eq!(
        ids(&chunk),
        vec![
            TIME,
            LAP_DIST,
            LAP_DIST_PCT,
            SPEED,
            THROTTLE,
            BRAKE,
            GEAR,
            RPM,
            DRS
        ]
    );
    assert!(chunk.column(STEERING).is_none());
    assert_eq!(chunk.row_count(), 10);
}

#[test]
fn no_drs_from_openf1_is_no_drs_column() {
    // 2026 on: drs is null in every sample
    let mut session: CachedSession = session();
    for sample in &mut session.car {
        sample.drs = None;
    }
    let lap: F1Lap = pole(&session);
    let chunk: Chunk = telemetry_chunk(&session, &lap, lap.car_rows.clone(), SPA_LENGTH_M).unwrap();
    assert!(chunk.column(DRS).is_none());
    assert!(chunk.column(SPEED).is_some());
}

#[test]
fn a_sample_missing_drs_among_others_is_off() {
    let mut session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let first: usize = lap.car_rows.start;
    session.car[first].drs = None;
    let chunk: Chunk = telemetry_chunk(&session, &lap, first..first + 3, SPA_LENGTH_M).unwrap();
    let Some(ColumnData::U8(drs)) = chunk.column(DRS) else {
        panic!("a DRS column");
    };
    assert_eq!(drs[0], 0);
    assert_eq!(drs[1], session.car[first + 1].drs.unwrap() as u8);
}

#[test]
fn time_is_microseconds_since_the_session_start() {
    // D2: the chunk starts at its first sample, counted from the session's date_start
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let rows: Range<usize> = lap.car_rows.start..lap.car_rows.start + 5;
    let chunk: Chunk = telemetry_chunk(&session, &lap, rows.clone(), SPA_LENGTH_M).unwrap();
    assert_eq!(
        chunk.start_us() as i64,
        session.car_us[rows.start] - session.start_us
    );
    let offsets: Vec<u32> = rows
        .map(|row| (session.car_us[row] - session.car_us[lap.car_rows.start]) as u32)
        .collect();
    assert_eq!(chunk.time(), offsets.as_slice());
}

#[test]
fn telemetry_values_in_our_units() {
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let rows: Range<usize> = lap.car_rows.clone();
    let chunk: Chunk = telemetry_chunk(&session, &lap, rows.clone(), SPA_LENGTH_M).unwrap();
    let car = &session.car[rows];
    // km/h -> m/s, 0..100 -> 0..1
    let speed: Vec<f32> = car.iter().map(|s| (s.speed / 3.6) as f32).collect();
    let throttle: Vec<f32> = car.iter().map(|s| (s.throttle / 100.0) as f32).collect();
    let brake: Vec<f32> = car.iter().map(|s| (s.brake / 100.0) as f32).collect();
    let rpm: Vec<f32> = car.iter().map(|s| s.rpm as f32).collect();
    assert_eq!(f32s(&chunk, SPEED), speed);
    assert_eq!(f32s(&chunk, THROTTLE), throttle);
    assert_eq!(f32s(&chunk, BRAKE), brake);
    assert_eq!(f32s(&chunk, RPM), rpm);
    let gear: Vec<i8> = car.iter().map(|s| s.n_gear as i8).collect();
    let drs: Vec<u8> = car.iter().map(|s| s.drs.unwrap() as u8).collect();
    assert_eq!(chunk.column(GEAR), Some(&ColumnData::I8(gear)));
    assert_eq!(chunk.column(DRS), Some(&ColumnData::U8(drs)));
}

#[test]
fn lap_distance_comes_from_the_laps_fraction() {
    // a chunk in the middle of the lap: its rows' fractions, and x 7004 m
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let rows: Range<usize> = lap.car_rows.start + 100..lap.car_rows.start + 120;
    let chunk: Chunk = telemetry_chunk(&session, &lap, rows, SPA_LENGTH_M).unwrap();
    let pct: Vec<f32> = lap.pct[100..120].iter().map(|p| *p as f32).collect();
    let distance: Vec<f32> = lap.pct[100..120]
        .iter()
        .map(|p| (p * SPA_LENGTH_M) as f32)
        .collect();
    assert_eq!(f32s(&chunk, LAP_DIST_PCT), pct);
    assert_eq!(f32s(&chunk, LAP_DIST), distance);
}

// ---------- the position chunk ----------

#[test]
fn position_is_time_and_x_y_z() {
    let session: CachedSession = session();
    let lap: F1Lap = pole(&session);
    let rows: Range<usize> = lap.location_rows.clone();
    let chunk: Chunk = position_chunk(&session, rows.clone()).unwrap();
    assert_eq!(ids(&chunk), vec![TIME, X, Y, Z]);
    assert_eq!(
        chunk.start_us() as i64,
        session.location_us[rows.start] - session.start_us
    );
    let x: Vec<f32> = session.location[rows.clone()]
        .iter()
        .map(|s| s.x as f32)
        .collect();
    let z: Vec<f32> = session.location[rows].iter().map(|s| s.z as f32).collect();
    assert_eq!(f32s(&chunk, X), x);
    assert_eq!(f32s(&chunk, Z), z);
}

#[test]
fn every_sector_of_every_lap_builds_and_encodes() {
    // both streams: what the import does
    let session: CachedSession = session();
    let telemetry_types: Vec<_> = telemetry_chunk(
        &session,
        &pole(&session),
        pole(&session).car_rows.start..pole(&session).car_rows.start + 1,
        SPA_LENGTH_M,
    )
    .unwrap()
    .columns()
    .iter()
    .map(|column| column.data.column_type())
    .collect();
    let max: usize = max_rows(&telemetry_types);
    for lap in split_laps(&session) {
        {
            let starts: Vec<i64> = sector_starts(&lap, &session.car_us, &SPA);
            for sector in 1..=3 {
                for rows in split(
                    sector_rows(&session.car_us, lap.car_rows.clone(), &starts, sector),
                    max,
                ) {
                    let chunk: Chunk = telemetry_chunk(&session, &lap, rows, SPA_LENGTH_M).unwrap();
                    assert_eq!(Chunk::decode(&chunk.encode()).unwrap(), chunk);
                }
                for rows in split(
                    sector_rows(
                        &session.location_us,
                        lap.location_rows.clone(),
                        &starts,
                        sector,
                    ),
                    max,
                ) {
                    let chunk: Chunk = position_chunk(&session, rows).unwrap();
                    assert_eq!(Chunk::decode(&chunk.encode()).unwrap(), chunk);
                }
            }
        }
    }
}
