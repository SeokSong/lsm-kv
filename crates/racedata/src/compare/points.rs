// what's read off two aligned laps: the time delta, corners, braking points, map meters
// (ports of prototype/align.py delta / to_xy and prototype/app.py corners / braking_points /
// nearest. the pop-up wording stays in the UI)
use super::CompareError;
use super::align::Aligned;

pub const EARTH_RADIUS_M: f64 = 6_371_000.0;
// a corner = the slowest point within this distance either side ...
pub const CORNER_WINDOW_M: f64 = 150.0;
// ... at least this much slower than the fastest point around it (25 km/h, in m/s)
pub const CORNER_MIN_DROP: f64 = 25.0 / 3.6;
// a braking point: the pedal goes past this
pub const BRAKE_ON: f64 = 0.2;
// the other car's braking point counts as "the same corner" within this, m
pub const BRAKE_PAIR_M: f64 = 100.0;

// time_target - time_comparison at every grid point (VRS's sign): above 0, the target lap
// got there later (slower so far), below 0 sooner
pub fn delta(target: &Aligned, comparison: &Aligned) -> Result<Vec<f64>, CompareError> {
    let same_grid: bool = target.grid.len() == comparison.grid.len()
        && target
            .grid
            .iter()
            .zip(&comparison.grid)
            .all(|(a, b)| (a - b).abs() <= 1e-8 + 1e-5 * b.abs());
    if !same_grid {
        return Err(CompareError::DifferentGrids);
    }
    Ok(target
        .time
        .iter()
        .zip(&comparison.time)
        .map(|(t, c)| t - c)
        .collect())
}

// degrees to meters east / north of (lat0, lon0). flat earth: fine over a few km
pub fn to_xy(lat: &[f64], lon: &[f64], lat0: f64, lon0: f64) -> (Vec<f64>, Vec<f64>) {
    let east: f64 = lat0.to_radians().cos() * EARTH_RADIUS_M;
    let x: Vec<f64> = lon.iter().map(|l| (l - lon0).to_radians() * east).collect();
    let y: Vec<f64> = lat
        .iter()
        .map(|l| (l - lat0).to_radians() * EARTH_RADIUS_M)
        .collect();
    (x, y)
}

// grid indexes of the slowest point of each corner between from_m and to_m (speed in m/s)
pub fn corners(speed: &[f64], step_m: f64, from_m: f64, to_m: f64) -> Vec<usize> {
    if speed.is_empty() {
        return Vec::new();
    }
    let half: usize = (CORNER_WINDOW_M / step_m) as usize;
    let first: usize = (from_m / step_m) as usize;
    let last: usize = ((to_m / step_m) as usize).min(speed.len() - 1);
    let mut found: Vec<usize> = Vec::new();
    for i in first..=last {
        let window: &[f64] = &speed[i.saturating_sub(half)..(i + half + 1).min(speed.len())];
        let low: f64 = window.iter().copied().fold(f64::INFINITY, f64::min);
        let high: f64 = window.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if speed[i] == low
            && high - speed[i] >= CORNER_MIN_DROP
            && found.last().is_none_or(|previous| i - previous > half)
        {
            found.push(i);
        }
    }
    found
}

// grid indexes where the pedal goes past BRAKE_ON, between first and last (both included)
pub fn braking_points(brake: &[f64], first: usize, last: usize) -> Vec<usize> {
    let last: usize = last.min(brake.len().saturating_sub(1));
    (first + 1..=last)
        .filter(|i| brake[*i] >= BRAKE_ON && brake[i - 1] < BRAKE_ON)
        .collect()
}

// the other car's braking point closest to this one, if it's within `within` m
pub fn nearest(distance: f64, others: &[f64], within: f64) -> Option<f64> {
    let closest: f64 = *others
        .iter()
        .min_by(|a, b| (*a - distance).abs().total_cmp(&(*b - distance).abs()))?;
    ((closest - distance).abs() <= within).then_some(closest)
}

#[cfg(test)]
mod tests;
