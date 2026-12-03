// one driver's session split into laps: which samples are in each lap, how far round the lap each
// car sample is (lap_dist_pct), and where the sectors start with either cut. md/OPENF1.md "Laps",
// "Lap distance", "Sectors"
use std::ops::Range;

use crate::openf1::time::parse_date;
use crate::openf1::types::{CachedSession, CarSample};

// where the sectors start (md/OPENF1.md "Sectors: two cuts")
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorCut {
    // where the lap fraction passes the track table's F1 lines: like sim laps
    Lines,
    // the official sector times, counted back from the lap's end
    Official,
}

#[derive(Debug, Clone, PartialEq)]
pub struct F1Lap {
    pub number: u16,
    // unix us: the lap's date_start, and the next lap's start (or start + lap_duration if earlier)
    pub start_us: i64,
    pub end_us: i64,
    // lap_duration and all three sector times, and not a pit out lap
    pub complete: bool,
    pub pit_out: bool,
    // the official lap time, complete laps only
    pub lap_time: Option<f64>,
    // the three official sector times when all three are there (also on a pit out lap)
    pub sector_times: Option<Vec<f64>>,
    // indexes into session.car / session.location: the samples from start_us up to end_us
    pub car_rows: Range<usize>,
    pub location_rows: Range<usize>,
    // lap_dist_pct of each car sample: pct[k] is car_rows.start + k
    pub pct: Vec<f64>,
}

pub fn split_laps(session: &CachedSession) -> Vec<F1Lap> {
    // every lap's start first: a lap ends where the next one starts
    let starts: Vec<Option<i64>> = session
        .laps
        .iter()
        .map(|lap| lap.date_start.as_deref().and_then(parse_date))
        .collect();

    let mut laps: Vec<F1Lap> = Vec::new();
    for (i, lap) in session.laps.iter().enumerate() {
        let Some(start) = starts[i] else {
            continue; // no start: nowhere to put the lap
        };
        let next: Option<i64> = starts[i + 1..].iter().flatten().next().copied();
        let by_duration: Option<i64> = lap
            .lap_duration
            .map(|seconds| start + seconds_to_us(seconds));
        // the earlier of the two: a pit out lap's duration runs past the next lap's start
        let end: i64 = match (by_duration, next) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => session.car_us.last().map_or(start, |last| last + 1),
        };

        let sector_times: Option<Vec<f64>> = match (
            lap.duration_sector_1,
            lap.duration_sector_2,
            lap.duration_sector_3,
        ) {
            (Some(a), Some(b), Some(c)) => Some(vec![a, b, c]),
            _ => None,
        };
        let complete: bool =
            lap.lap_duration.is_some() && sector_times.is_some() && !lap.is_pit_out_lap;

        let car_rows: Range<usize> = rows_between(&session.car_us, start, end);
        let location_rows: Range<usize> = rows_between(&session.location_us, start, end);
        let pct: Vec<f64> = lap_fraction(
            &session.car[car_rows.clone()],
            &session.car_us[car_rows.clone()],
            start,
            end,
        );

        laps.push(F1Lap {
            number: lap.lap_number,
            start_us: start,
            end_us: end,
            complete,
            pit_out: lap.is_pit_out_lap,
            lap_time: if complete { lap.lap_duration } else { None },
            sector_times,
            car_rows,
            location_rows,
            pct,
        });
    }
    laps
}

// how far round the lap each sample is, 0..1: speed x time added up (trapezoids), plus the bit
// before the first sample and after the last at their own speed, divided by the whole
pub fn lap_fraction(car: &[CarSample], times: &[i64], start_us: i64, end_us: i64) -> Vec<f64> {
    let (Some(first), Some(last)) = (car.first(), car.last()) else {
        return Vec::new();
    };
    let speed = |sample: &CarSample| sample.speed / 3.6; // m/s
    let seconds = |from: i64, to: i64| (to - from) as f64 / 1e6;

    let mut distance: Vec<f64> = Vec::with_capacity(car.len());
    distance.push(speed(first) * seconds(start_us, times[0]));
    for k in 1..car.len() {
        let average: f64 = (speed(&car[k - 1]) + speed(&car[k])) / 2.0;
        distance.push(distance[k - 1] + average * seconds(times[k - 1], times[k]));
    }
    let tail: f64 = speed(last) * seconds(times[car.len() - 1], end_us);
    let total: f64 = distance[car.len() - 1] + tail;
    if total <= 0.0 {
        return vec![0.0; car.len()]; // never moved
    }
    distance.iter().map(|d| d / total).collect()
}

// where S2, S3, ... start (unix us): one per line
pub fn sector_starts(lap: &F1Lap, car_us: &[i64], cut: SectorCut, lines: &[f64]) -> Vec<i64> {
    // official: back from the lap's end (S3 = end - sector 3, S2 = S3 - sector 2). counting
    // forward from date_start would be off by the garage time on a pit out lap
    if cut == SectorCut::Official
        && let Some(times) = &lap.sector_times
        && times.len() == lines.len() + 1
    {
        let mut starts: Vec<i64> = vec![0; lines.len()];
        let mut at: i64 = lap.end_us;
        for k in (0..lines.len()).rev() {
            at -= seconds_to_us(times[k + 1]);
            starts[k] = at;
        }
        return starts;
    }

    // lines (or no official times): where the lap fraction first passes each line. it only goes
    // up, so the first sample past it is the crossing: never back, like sim
    let times: &[i64] = &car_us[lap.car_rows.clone()];
    lines
        .iter()
        .map(|&line| match lap.pct.iter().position(|&pct| pct >= line) {
            None => lap.end_us, // never reached
            Some(0) => lap.start_us,
            Some(k) => {
                let (before, after) = (lap.pct[k - 1], lap.pct[k]);
                let f: f64 = if after > before {
                    (line - before) / (after - before)
                } else {
                    0.0
                };
                times[k - 1] + ((times[k] - times[k - 1]) as f64 * f).round() as i64
            }
        })
        .collect()
}

// which sector a time is in: 1 + how many sector starts are at or before it
pub fn sector_of(time_us: i64, starts: &[i64]) -> u8 {
    1 + starts.iter().filter(|&&start| time_us >= start).count() as u8
}

// the indexes of the times from start (included) to end (not included). times are in order
fn rows_between(times: &[i64], start: i64, end: i64) -> Range<usize> {
    times.partition_point(|t| *t < start)..times.partition_point(|t| *t < end)
}

fn seconds_to_us(seconds: f64) -> i64 {
    (seconds * 1e6).round() as i64
}

#[cfg(test)]
mod tests;
