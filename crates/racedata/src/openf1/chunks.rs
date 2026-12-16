// a lap's samples as chunks: the rows of one sector, cut into pieces of at most max_rows, each
// piece one chunk (md/OPENF1.md "Channels", "Sectors"). like import/columns.rs for .ibt files
use std::ops::Range;

use crate::chunk::{
    BRAKE, Chunk, ChunkError, Column, ColumnData, DRS, GEAR, LAP_DIST, LAP_DIST_PCT, RPM, SPEED,
    THROTTLE, TIME, X, Y, Z,
};
use crate::openf1::laps::{F1Lap, sector_of};
use crate::openf1::types::{CachedSession, CarSample, LocationSample};

// the rows (inside `rows`, a lap's car_rows or location_rows) whose time is in `sector`.
// times only go up and so does the sector, so they're one run
pub fn sector_rows(times: &[i64], rows: Range<usize>, starts: &[i64], sector: u8) -> Range<usize> {
    let lap_times: &[i64] = &times[rows.clone()];
    // partition_point counts from the start of the slice, so both get rows.start added
    let first: usize = lap_times.partition_point(|t| sector_of(*t, starts) < sector);
    let end: usize = lap_times.partition_point(|t| sector_of(*t, starts) <= sector);
    rows.start + first..rows.start + end
}

// cuts a run of rows into pieces of at most max_rows: 100..1400 with 512 -> 100..612, 612..1124, 1124..1400
pub fn split(rows: Range<usize>, max_rows: usize) -> Vec<Range<usize>> {
    let mut pieces: Vec<Range<usize>> = Vec::new();
    let mut at: usize = rows.start;
    while at < rows.end {
        let end: usize = (at + max_rows).min(rows.end);
        pieces.push(at..end);
        at = end;
    }
    pieces
}

// one telemetry chunk: car samples `rows` (inside lap.car_rows)
pub fn telemetry_chunk(
    session: &CachedSession,
    lap: &F1Lap,
    rows: Range<usize>,
    lap_length_m: f64,
) -> Result<Chunk, ChunkError> {
    let (start_us, time): (u64, Column) =
        time_column(&session.car_us[rows.clone()], session.start_us);
    let car: &[CarSample] = &session.car[rows.clone()];
    // lap.pct counts from the lap's first car sample, not from the session's
    let pct: &[f64] = &lap.pct[rows.start - lap.car_rows.start..rows.end - lap.car_rows.start];

    let mut columns: Vec<Column> = vec![
        time,
        f32_column(LAP_DIST, pct.iter().map(|p| p * lap_length_m)),
        f32_column(LAP_DIST_PCT, pct.iter().copied()),
        f32_column(SPEED, car.iter().map(|s| s.speed / 3.6)), // km/h -> m/s
        f32_column(THROTTLE, car.iter().map(|s| s.throttle / 100.0)),
        f32_column(BRAKE, car.iter().map(|s| s.brake / 100.0)),
        Column {
            id: GEAR,
            data: ColumnData::I8(car.iter().map(|s| s.n_gear as i8).collect()),
        },
        f32_column(RPM, car.iter().map(|s| s.rpm)),
    ];
    // DRS only when OpenF1 sends it (not from 2026 on): no column, like an .ibt file without it.
    // a sample missing it among ones that have it counts as 0 (off)
    if car.iter().any(|s| s.drs.is_some()) {
        columns.push(Column {
            id: DRS,
            data: ColumnData::U8(car.iter().map(|s| s.drs.unwrap_or(0) as u8).collect()),
        });
    }
    Chunk::new(start_us, columns)
}

// one position chunk: location samples `rows` (inside lap.location_rows)
pub fn position_chunk(session: &CachedSession, rows: Range<usize>) -> Result<Chunk, ChunkError> {
    let (start_us, time): (u64, Column) =
        time_column(&session.location_us[rows.clone()], session.start_us);
    let location: &[LocationSample] = &session.location[rows];
    Chunk::new(
        start_us,
        vec![
            time,
            f32_column(X, location.iter().map(|s| s.x)),
            f32_column(Y, location.iter().map(|s| s.y)),
            f32_column(Z, location.iter().map(|s| s.z)),
        ],
    )
}

// the chunk's start (us since the session started, D2) and its TIME column (us since that start)
fn time_column(times: &[i64], session_start_us: i64) -> (u64, Column) {
    let first: i64 = times[0];
    let start_us: u64 = (first - session_start_us) as u64;
    let offsets: Vec<u32> = times.iter().map(|t| (t - first) as u32).collect();
    (
        start_us,
        Column {
            id: TIME,
            data: ColumnData::U32(offsets),
        },
    )
}

// any f64 values as an f32 column: f32_column(SPEED, samples.iter().map(|s| s.speed / 3.6))
fn f32_column(id: u16, values: impl Iterator<Item = f64>) -> Column {
    Column {
        id,
        data: ColumnData::F32(values.map(|value| value as f32).collect()),
    }
}

#[cfg(test)]
mod tests;
