// one lap on the distance grid (port of prototype/align.py):
//
//   lap fraction x track length = distance (m). two laps go on the target's length (an F1 lap's
//   real 7004 m Spa on iRacing's 6929 m): the same lap fraction is the same point
//   -> keep only rows that move forward (a stopped car's position jitters back and forth)
//   -> stretch to exactly 0 m and the track length, from the samples
//   -> every step_m meters: time and every channel (linear, held for gear / DRS / F1 brake)
use std::collections::BTreeMap;

use crate::read::{LapData, Series};

use super::grid::{forward_only, grid_for, interp, step_at};
use super::{CompareError, Event, Source};

// whole-number channels: hold the last value instead of interpolating (no gear 3.4)
pub const STEP_CHANNELS: &[&str] = &["gear", "drs"];
// F1 adds the brake: OpenF1's brake is on / off, so it holds until the next sample (no ramps)
pub const F1_STEP_CHANNELS: &[&str] = &["gear", "drs", "brake"];

#[derive(Debug, Clone, PartialEq)]
pub struct Aligned {
    // distance, m: 0, step, 2 x step, ..., track length
    pub grid: Vec<f64>,
    // s since the lap passed 0 m, at each grid point
    pub time: Vec<f64>,
    // every channel at each grid point (md/CHUNK.md names, stored units)
    pub channels: BTreeMap<String, Vec<f64>>,
    // at each grid point, for the map: sim lat, lon. F1 x, y (OpenF1's units). empty: none
    pub position: BTreeMap<String, Vec<f64>>,
    pub events: Vec<Event>,
    // the real samples, for drawing them as dots: row indexes into the lap's arrays (the
    // forward-only rows) and their distance, m
    pub sample_rows: Vec<usize>,
    pub sample_distance: Vec<f64>,
}

impl Aligned {
    // time from 0 m to the track length. differs from iRacing's lap time by a few ms: iRacing's
    // timing line is ~0.5 m before the point where the lap fraction wraps
    pub fn lap_time(&self) -> f64 {
        self.time[self.time.len() - 1]
    }

    // the grid point closest to a distance
    pub fn index_at(&self, distance: f64) -> usize {
        let step: f64 = self.grid[1] - self.grid[0];
        let index: f64 = (distance / step).round().max(0.0);
        (index as usize).min(self.grid.len() - 1)
    }

    pub fn channel(&self, name: &str) -> Option<&[f64]> {
        self.channels.get(name).map(Vec::as_slice)
    }

    // the lap put back on the grid by where it really was. along: for each grid point, where
    // that point really is on the grid, m (fit.rs: the nearest point on the other lap's line).
    // for an F1 lap against a sim lap: OpenF1's lap fraction comes from speed x time and is
    // 8-35 m off along Spa, so the same meter wasn't the same place.
    //   only rows that move forward along it count (fit noise, like a stopped car's jitter)
    //   time and position: before its first point (an F1 lap starting past the sim's line)
    //   they go on at the first stretch's pace / direction (time then counts from 0 at 0 m
    //   again), past its last the same. channels hold their ends
    pub fn moved(&self, along: &[f64], source: Source) -> Aligned {
        let (keep, _) = forward_only(along, &self.time, f64::INFINITY);
        if keep.len() < 2 {
            return self.clone();
        }
        let at: Vec<f64> = pick(along, &keep);
        let step: &[&str] = step_channels(source);
        let regrid = |name: &str, values: &[f64]| -> Vec<f64> {
            let values: Vec<f64> = pick(values, &keep);
            if step.contains(&name) {
                step_at(&self.grid, &at, &values)
            } else {
                interp(&self.grid, &at, &values)
            }
        };
        let time: Vec<f64> = extended(&self.grid, &at, &pick(&self.time, &keep));
        let zero: f64 = time[0];
        // a distance on the old grid -> where it really is
        let place = |distance: &[f64]| -> Vec<f64> { interp(distance, &self.grid, along) };
        Aligned {
            grid: self.grid.clone(),
            time: time.iter().map(|t| t - zero).collect(),
            channels: self
                .channels
                .iter()
                .map(|(name, values)| (name.clone(), regrid(name, values)))
                .collect(),
            position: self
                .position
                .iter()
                .map(|(name, values)| {
                    (
                        name.clone(),
                        extended(&self.grid, &at, &pick(values, &keep)),
                    )
                })
                .collect(),
            events: self
                .events
                .iter()
                .map(|event| Event {
                    distance: place(&[event.distance])[0],
                    ..event.clone()
                })
                .collect(),
            sample_rows: self.sample_rows.clone(),
            sample_distance: place(&self.sample_distance),
        }
    }
}

// along (fit.rs) is averaged over this far each side, m: its difference from the lap's own grid
pub const ALONG_SMOOTH_M: f64 = 100.0;

// along with its wobble taken out. OpenF1's own distance (speed x time) is right over a few
// meters and drifts over hundreds; the nearest point on the other line is the other way round
// (the F1 line is straight pieces ~20 m long, a few meters off to the side): so keep the lap's
// own distance and average only how far it's off. the ends average over what's there
pub fn smoothed_along(along: &[f64], step_m: f64) -> Vec<f64> {
    let n: usize = along.len();
    let half: usize = (ALONG_SMOOTH_M / step_m).round() as usize;
    let mut sum: Vec<f64> = Vec::with_capacity(n + 1);
    sum.push(0.0);
    for (i, a) in along.iter().enumerate() {
        sum.push(sum[i] + (a - i as f64 * step_m));
    }
    (0..n)
        .map(|i| {
            let (from, to) = (i.saturating_sub(half), (i + half).min(n - 1));
            let off: f64 = (sum[to + 1] - sum[from]) / (to - from + 1) as f64;
            i as f64 * step_m + off
        })
        .collect()
}

fn step_channels(source: Source) -> &'static [&'static str] {
    match source {
        Source::Sim => STEP_CHANNELS,
        Source::F1 => F1_STEP_CHANNELS,
    }
}

// how far time and position are carried on past the ends of the rows: their pace over this
// stretch, m
pub const EXTEND_OVER_M: f64 = 40.0;

// interp, but past either end the line goes on at the pace of the last EXTEND_OVER_M instead of
// holding its value (time keeps running before the first row, the car keeps its direction)
pub fn extended(at: &[f64], xs: &[f64], ys: &[f64]) -> Vec<f64> {
    let n: usize = xs.len();
    let slope = |a: usize, b: usize| -> f64 {
        if xs[b] == xs[a] {
            0.0
        } else {
            (ys[b] - ys[a]) / (xs[b] - xs[a])
        }
    };
    let first: usize = xs
        .partition_point(|x| *x < xs[0] + EXTEND_OVER_M)
        .min(n - 1);
    let last: usize = xs
        .partition_point(|x| *x <= xs[n - 1] - EXTEND_OVER_M)
        .saturating_sub(1);
    let (start, end) = (slope(0, first), slope(last, n - 1));
    let inside: Vec<f64> = interp(at, xs, ys);
    at.iter()
        .zip(inside)
        .map(|(x, value)| {
            if *x < xs[0] {
                ys[0] - (xs[0] - x) * start
            } else if *x > xs[n - 1] {
                ys[n - 1] + (x - xs[n - 1]) * end
            } else {
                value
            }
        })
        .collect()
}

fn find<'a>(list: &'a [Series], name: &str) -> Option<&'a [f64]> {
    list.iter()
        .find(|series| series.name == name)
        .map(|series| series.values.as_slice())
}

fn pick(values: &[f64], rows: &[usize]) -> Vec<f64> {
    rows.iter().map(|row| values[*row]).collect()
}

// length: the track length to put the lap on (the target's, when comparing)
pub fn align(
    lap: &LapData,
    source: Source,
    length: f64,
    step_m: f64,
    min_event_s: f64,
) -> Result<Aligned, CompareError> {
    let step_channels: &[&str] = step_channels(source);
    let pct: &[f64] =
        find(&lap.channels, "lap_dist_pct").ok_or(CompareError::MissingChannel("lap_dist_pct"))?;
    let all_distance: Vec<f64> = pct.iter().map(|p| p * length).collect();
    let (keep, events) = forward_only(&all_distance, &lap.time, min_event_s);
    let mut distance: Vec<f64> = pick(&all_distance, &keep);
    let mut time: Vec<f64> = pick(&lap.time, &keep);
    if distance.len() < 2 {
        return Err(CompareError::TooFewRows);
    }

    // stretch to 0 m and the track length: carry the speed of the first / last two samples on.
    // less than one sample (~1 m) each side, so the channels just hold their nearest value
    let start: bool = distance[0] > 0.0;
    let end: bool = distance[distance.len() - 1] < length;
    if start {
        let slope: f64 = (time[1] - time[0]) / (distance[1] - distance[0]);
        time.insert(0, time[0] - distance[0] * slope);
        distance.insert(0, 0.0);
    }
    if end {
        let n: usize = distance.len();
        let slope: f64 = (time[n - 1] - time[n - 2]) / (distance[n - 1] - distance[n - 2]);
        time.push(time[n - 1] + (length - distance[n - 1]) * slope);
        distance.push(length);
    }
    // s since the lap's start, for F1 position rows below
    let lap_time: Vec<f64> = time.clone();
    let zero: f64 = time[0];
    let time: Vec<f64> = time.iter().map(|t| t - zero).collect();

    let padded = |values: &[f64]| -> Vec<f64> {
        let mut out: Vec<f64> = pick(values, &keep);
        if start {
            out.insert(0, out[0]);
        }
        if end {
            out.push(out[out.len() - 1]);
        }
        out
    };

    let grid: Vec<f64> = grid_for(length, step_m);

    let on_grid = |name: &str, values: &[f64]| -> Vec<f64> {
        let values: Vec<f64> = padded(values);
        if step_channels.contains(&name) {
            step_at(&grid, &distance, &values)
        } else {
            interp(&grid, &distance, &values)
        }
    };

    let mut position: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let lat_lon = (find(&lap.position, "lat"), find(&lap.position, "lon"));
    let x_y = (find(&lap.position, "x"), find(&lap.position, "y"));
    if let (Some(lat), Some(lon)) = lat_lon {
        // sim: lat / lon come from the same rows as the channels
        position.insert(String::from("lat"), on_grid("lat", lat));
        position.insert(String::from("lon"), on_grid("lon", lon));
    } else if let (Some(x), Some(y)) = x_y
        && lap.position_time.len() >= 2
    {
        // F1: x / y rows at their own moments. their distance comes from the car data's
        // time -> distance, then forward-only rows go on the grid like any channel
        let row_distance: Vec<f64> = interp(&lap.position_time, &lap_time, &distance);
        let (rows, _) = forward_only(&row_distance, &lap.position_time, min_event_s);
        let at: Vec<f64> = pick(&row_distance, &rows);
        position.insert(String::from("x"), interp(&grid, &at, &pick(x, &rows)));
        position.insert(String::from("y"), interp(&grid, &at, &pick(y, &rows)));
    }

    let channels: BTreeMap<String, Vec<f64>> = lap
        .channels
        .iter()
        .map(|series| (series.name.clone(), on_grid(&series.name, &series.values)))
        .collect();

    Ok(Aligned {
        time: interp(&grid, &distance, &time),
        grid,
        channels,
        position,
        events,
        sample_distance: pick(&all_distance, &keep),
        sample_rows: keep,
    })
}

#[cfg(test)]
mod tests;
