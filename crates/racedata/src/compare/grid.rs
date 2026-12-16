// the distance grid and what numpy did for the prototype (prototype/align.py): interp,
// searchsorted, arange. plain Vec<f64>, no array crate
use serde::Serialize;

// grid spacing, m. 60 Hz at 300 km/h is ~1.4 m per sample
pub const STEP_M: f64 = 1.0;
// dropped stretches shorter than this aren't worth a marker (one jittery sample while slow)
pub const MIN_EVENT_S: f64 = 0.5;

// a stretch where the car didn't move forward: stopped, spun, went backwards
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Event {
    // m, where it happened (the furthest point reached before it)
    pub distance: f64,
    // from the last row before it to the first row past it
    pub seconds: f64,
    // rows dropped
    pub rows: usize,
}

// indexes of the rows past the furthest point so far, and the stretches that weren't.
// a stopped car's position jitters back and forth: only rows that move forward are kept
pub fn forward_only(distance: &[f64], time: &[f64], min_event_s: f64) -> (Vec<usize>, Vec<Event>) {
    let mut keep: Vec<usize> = Vec::new();
    let mut events: Vec<Event> = Vec::new();
    let mut furthest: f64 = f64::NEG_INFINITY;
    let mut dropped: usize = 0;
    for (row, here) in distance.iter().enumerate() {
        if *here > furthest {
            if let Some(last) = keep.last()
                && dropped > 0
            {
                let seconds: f64 = time[row] - time[*last];
                if seconds >= min_event_s {
                    events.push(Event {
                        distance: furthest,
                        seconds,
                        rows: dropped,
                    });
                }
            }
            keep.push(row);
            furthest = *here;
            dropped = 0;
        } else {
            dropped += 1;
        }
    }
    // stopped and never moved on before the lap's rows end
    if let (Some(last), Some(end)) = (keep.last(), time.last())
        && dropped > 0
    {
        let seconds: f64 = end - time[*last];
        if seconds >= min_event_s {
            events.push(Event {
                distance: furthest,
                seconds,
                rows: dropped,
            });
        }
    }
    (keep, events)
}

// 0, step, 2 x step, ..., then the track length itself (numpy: arange, then append)
pub fn grid_for(track_length_m: f64, step_m: f64) -> Vec<f64> {
    let count: usize = (track_length_m / step_m).ceil() as usize;
    let mut grid: Vec<f64> = (0..count).map(|i| i as f64 * step_m).collect();
    if grid.last().is_none_or(|last| *last < track_length_m) {
        grid.push(track_length_m);
    }
    grid
}

// the value of a line through (xs, ys) at each point of at, like numpy.interp: straight lines
// between the points, the first / last value outside them. xs must increase
pub fn interp(at: &[f64], xs: &[f64], ys: &[f64]) -> Vec<f64> {
    at.iter().map(|x| interp_one(*x, xs, ys)).collect()
}

fn interp_one(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    let n: usize = xs.len();
    if n == 0 {
        return f64::NAN;
    }
    if x <= xs[0] {
        return ys[0];
    }
    if x >= xs[n - 1] {
        return ys[n - 1];
    }
    // xs[j] <= x < xs[j + 1]
    let j: usize = xs.partition_point(|v| *v <= x) - 1;
    let slope: f64 = (ys[j + 1] - ys[j]) / (xs[j + 1] - xs[j]);
    slope * (x - xs[j]) + ys[j]
}

// the value of the last row at or before each point of at, no blending (gear: never 3.4).
// before the first row: the first value. numpy: searchsorted(side="right") - 1, clipped
pub fn step_at(at: &[f64], xs: &[f64], ys: &[f64]) -> Vec<f64> {
    at.iter()
        .map(|x| {
            let after: usize = xs.partition_point(|v| *v <= *x);
            ys[after.saturating_sub(1).min(ys.len() - 1)]
        })
        .collect()
}

#[cfg(test)]
mod tests;
