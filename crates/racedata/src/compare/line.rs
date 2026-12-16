// the racing line, from map positions on the grid in meters (x east, y north):
// - line distance: how far the comparison's line is from the target's, left or right (VRS
//   "LINE DISTANCE", "0.64 m L")
// - turn radius: how tight the line bends (VRS "TURN RADIUS"), None on straights
// only for laps in the same map frame: two sim laps (lat / lon), or two F1 laps (OpenF1 x / y)

// turn radius: the circle through the points this far behind and ahead, m. VRS's chart is
// noisy, a wider window smooths it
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

// at each grid point: the radius of the circle through the points TURN_WINDOW_M behind, here,
// and TURN_WINDOW_M ahead, m. None near the ends, on straights, and over MAX_TURN_RADIUS_M
pub fn turn_radius(x: &[f64], y: &[f64], step_m: f64) -> Vec<Option<f64>> {
    let n: usize = x.len();
    let k: usize = ((TURN_WINDOW_M / step_m).round() as usize).max(1);
    (0..n)
        .map(|i| {
            if i < k || i + k >= n {
                return None;
            }
            let radius: f64 =
                circle_radius((x[i - k], y[i - k]), (x[i], y[i]), (x[i + k], y[i + k]))?;
            (radius <= MAX_TURN_RADIUS_M).then_some(radius)
        })
        .collect()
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
