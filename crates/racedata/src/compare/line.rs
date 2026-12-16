// the racing line, from map positions on the grid in meters (x east, y north):
// - line distance: how far the comparison's line is from the target's, left or right (VRS
//   "LINE DISTANCE", "0.64 m L")
// - turn radius: how tight the line bends (VRS "TURN RADIUS"), None on straights
// only for laps in the same map frame: two sim laps (lat / lon), or two F1 laps (OpenF1 x / y)

// turn radius: the circle through the points at least this far behind and ahead, m. VRS's
// chart is noisy, a wider window smooths it
pub const TURN_WINDOW_M: f64 = 10.0;
// above this the line counts as straight: None
pub const MAX_TURN_RADIUS_M: f64 = 500.0;

// at each grid point: the comparison's distance from the target's line, sideways only, m.
// above 0: the comparison is to the left of the target (looking along the target's direction),
// below 0 to the right. the along-track part is left out: the laps' grid points can sit a
// little apart along the track
pub fn line_distance(
    target_x: &[f64],
    target_y: &[f64],
    other_x: &[f64],
    other_y: &[f64],
) -> Vec<f64> {
    let n: usize = target_x.len();
    (0..n)
        .map(|i| {
            // the target's direction here: from the point before to the point after
            let before: usize = i.saturating_sub(1);
            let after: usize = (i + 1).min(n - 1);
            let dx: f64 = target_x[after] - target_x[before];
            let dy: f64 = target_y[after] - target_y[before];
            let length: f64 = dx.hypot(dy);
            if length == 0.0 {
                return 0.0;
            }
            // cross product of the direction and the gap: > 0 when the gap points left
            let gap_x: f64 = other_x[i] - target_x[i];
            let gap_y: f64 = other_y[i] - target_y[i];
            (dx * gap_y - dy * gap_x) / length
        })
        .collect()
}

// at each grid point: the radius of the circle through the points `window` behind, here, and
// `window` ahead, m. None near the ends, on straights, and over MAX_TURN_RADIUS_M.
// samples: the distances (m) the lap was really measured at. between them the line is straight
// (interpolated), so a lap measured every ~20 m (OpenF1, ~4 a second) is a chain of straight
// pieces: a short window sees "straight" on a piece and a tight turn at each joint. so where the
// samples are far apart, the line is first averaged over one sample gap (that irons the joints
// out) and the window grows to two gaps. iRacing's ~1 m gaps change almost nothing.
// no samples: no smoothing, the window is TURN_WINDOW_M
pub fn turn_radius(x: &[f64], y: &[f64], step_m: f64, samples: &[f64]) -> Vec<Option<f64>> {
    let n: usize = x.len();
    let gap: Vec<f64> = sample_gaps(samples, n, step_m);
    let points = |meters: f64| -> usize { (meters / step_m).round() as usize };
    let (x, y) = smoothed(x, y, &gap, step_m);
    (0..n)
        .map(|i| {
            let k: usize = points(TURN_WINDOW_M.max(2.0 * gap[i])).max(1);
            if i < k || i + k >= n {
                return None;
            }
            let radius: f64 =
                circle_radius((x[i - k], y[i - k]), (x[i], y[i]), (x[i + k], y[i + k]))?;
            (radius <= MAX_TURN_RADIUS_M).then_some(radius)
        })
        .collect()
}

// at each grid point: how far apart the two samples around it are, m. 0 outside the samples
fn sample_gaps(samples: &[f64], n: usize, step_m: f64) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let at: f64 = i as f64 * step_m;
            // the first sample past this point
            let after: usize = samples.partition_point(|s| *s <= at);
            if after == 0 || after == samples.len() {
                return 0.0;
            }
            samples[after] - samples[after - 1]
        })
        .collect()
}

// each point averaged with its neighbors over one sample gap (half a gap each side)
fn smoothed(x: &[f64], y: &[f64], gap: &[f64], step_m: f64) -> (Vec<f64>, Vec<f64>) {
    let n: usize = x.len();
    let sums = |values: &[f64]| -> Vec<f64> {
        let mut sum: Vec<f64> = Vec::with_capacity(n + 1);
        sum.push(0.0);
        for v in values {
            sum.push(sum[sum.len() - 1] + v);
        }
        sum
    };
    let (sum_x, sum_y) = (sums(x), sums(y));
    let average = |sum: &[f64], i: usize, g: f64| -> f64 {
        let half: usize = (g / 2.0 / step_m).round() as usize;
        let (from, to) = (i.saturating_sub(half), (i + half).min(n - 1));
        (sum[to + 1] - sum[from]) / (to - from + 1) as f64
    };
    let out_x: Vec<f64> = gap
        .iter()
        .enumerate()
        .map(|(i, g)| average(&sum_x, i, *g))
        .collect();
    let out_y: Vec<f64> = gap
        .iter()
        .enumerate()
        .map(|(i, g)| average(&sum_y, i, *g))
        .collect();
    (out_x, out_y)
}

// the circle through three points: a b c / (4 x area). None when they're on one line
fn circle_radius(p: (f64, f64), q: (f64, f64), r: (f64, f64)) -> Option<f64> {
    let a: f64 = (q.0 - r.0).hypot(q.1 - r.1);
    let b: f64 = (p.0 - r.0).hypot(p.1 - r.1);
    let c: f64 = (p.0 - q.0).hypot(p.1 - q.1);
    let twice_area: f64 = ((q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)).abs();
    if twice_area == 0.0 {
        return None;
    }
    Some(a * b * c / (2.0 * twice_area))
}

#[cfg(test)]
mod tests;
