// written by Claude: line distance (VRS "0.64 m L") and turn radius on known shapes
use super::*;

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

// a straight line north, a point per meter
fn north(n: usize, x: f64) -> (Vec<f64>, Vec<f64>) {
    (vec![x; n], (0..n).map(|i| i as f64).collect())
}

// a circle of radius r around (0, 0), a point per meter, counter-clockwise (turning left)
fn circle(r: f64, n: usize) -> (Vec<f64>, Vec<f64>) {
    let x: Vec<f64> = (0..n).map(|i| r * (i as f64 / r).cos()).collect();
    let y: Vec<f64> = (0..n).map(|i| r * (i as f64 / r).sin()).collect();
    (x, y)
}

// ---------- line distance ----------

#[test]
fn a_line_to_the_left_is_above_0() {
    // driving north, west is left
    let (tx, ty) = north(50, 0.0);
    let (ox, oy) = north(50, -0.64);
    let d: Vec<f64> = line_distance(&tx, &ty, &ox, &oy);
    assert!(d.iter().all(|v| close(*v, 0.64, 1e-12)), "{d:?}");
}

#[test]
fn a_line_to_the_right_is_below_0() {
    let (tx, ty) = north(50, 0.0);
    let (ox, oy) = north(50, 1.5);
    assert!(
        line_distance(&tx, &ty, &ox, &oy)
            .iter()
            .all(|v| close(*v, -1.5, 1e-12))
    );
}

#[test]
fn the_same_line_is_0_apart() {
    let (x, y) = circle(80.0, 200);
    assert!(line_distance(&x, &y, &x, &y).iter().all(|v| *v == 0.0));
}

#[test]
fn a_gap_along_the_track_is_not_line_distance() {
    // the comparison 3 m further up the same straight: 0 sideways
    let (tx, ty) = north(50, 0.0);
    let oy: Vec<f64> = ty.iter().map(|y| y + 3.0).collect();
    assert!(
        line_distance(&tx, &ty, &tx, &oy)
            .iter()
            .all(|v| close(*v, 0.0, 1e-12))
    );
}

#[test]
fn inside_a_left_hander_is_left() {
    // the comparison on a tighter circle (inside of a left turn) is to the left
    let (tx, ty) = circle(100.0, 150);
    let ox: Vec<f64> = tx.iter().map(|x| x * 0.99).collect();
    let oy: Vec<f64> = ty.iter().map(|y| y * 0.99).collect();
    let d: Vec<f64> = line_distance(&tx, &ty, &ox, &oy);
    assert!(
        d[1..149].iter().all(|v| close(*v, 1.0, 1e-3)),
        "{:?}",
        &d[..5]
    );
}

#[test]
fn a_standing_target_has_no_direction_and_counts_0() {
    let d: Vec<f64> = line_distance(&[0.0, 0.0], &[0.0, 0.0], &[5.0, 5.0], &[5.0, 5.0]);
    assert_eq!(d, vec![0.0, 0.0]);
}

// ---------- turn radius ----------

#[test]
fn a_circle_has_its_radius() {
    let (x, y) = circle(80.0, 300);
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &[]);
    for r in &radius[10..290] {
        assert!(close(r.unwrap(), 80.0, 1e-6), "{r:?}");
    }
}

#[test]
fn the_ends_have_no_radius() {
    // the window needs TURN_WINDOW_M of line on both sides
    let (x, y) = circle(80.0, 300);
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &[]);
    assert!(radius[..10].iter().all(Option::is_none));
    assert!(radius[290..].iter().all(Option::is_none));
    assert_eq!(radius.len(), 300);
}

#[test]
fn a_straight_has_no_radius() {
    let (x, y) = north(100, 0.0);
    assert!(turn_radius(&x, &y, 1.0, &[]).iter().all(Option::is_none));
}

#[test]
fn a_gentle_bend_counts_as_straight() {
    let (x, y) = circle(MAX_TURN_RADIUS_M * 2.0, 200);
    assert!(turn_radius(&x, &y, 1.0, &[]).iter().all(Option::is_none));
    let (x, y) = circle(MAX_TURN_RADIUS_M * 0.9, 200);
    assert!(turn_radius(&x, &y, 1.0, &[])[100].is_some());
}

#[test]
fn the_window_is_in_meters_not_points() {
    // half-meter steps: the same circle, the same radius
    let r: f64 = 60.0;
    let x: Vec<f64> = (0..400).map(|i| r * (i as f64 * 0.5 / r).cos()).collect();
    let y: Vec<f64> = (0..400).map(|i| r * (i as f64 * 0.5 / r).sin()).collect();
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 0.5, &[]);
    assert!(radius[19].is_none());
    assert!(close(radius[20].unwrap(), r, 1e-6));
}

// a circle measured every `gap` m (the samples), straight lines between them on a 1 m grid:
// what an OpenF1 lap looks like after align
fn sampled_circle(r: f64, n: usize, gap: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let (cx, cy) = circle(r, n);
    let samples: Vec<f64> = (0..n).step_by(gap).map(|i| i as f64).collect();
    let mut x: Vec<f64> = Vec::with_capacity(n);
    let mut y: Vec<f64> = Vec::with_capacity(n);
    for i in 0..n {
        let a: usize = i / gap * gap;
        let b: usize = (a + gap).min(n - 1);
        let f: f64 = if b == a {
            0.0
        } else {
            (i - a) as f64 / (b - a) as f64
        };
        x.push(cx[a] + (cx[b] - cx[a]) * f);
        y.push(cy[a] + (cy[b] - cy[a]) * f);
    }
    (x, y, samples)
}

#[test]
fn a_circle_measured_every_20_m_has_its_radius() {
    let (x, y, samples) = sampled_circle(80.0, 600, 20);
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &samples);
    for r in &radius[60..540] {
        let r: f64 = r.expect("a radius in the middle");
        assert!(close(r, 80.0, 8.0), "{r}");
    }
}

#[test]
fn without_its_samples_the_same_line_comes_out_jagged() {
    // what the comparison showed before: straight pieces and sharp joints
    let (x, y, _) = sampled_circle(80.0, 600, 20);
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &[]);
    assert!(
        radius[60..540]
            .iter()
            .any(|r| r.is_none_or(|r| !close(r, 80.0, 20.0)))
    );
}

#[test]
fn far_apart_samples_widen_the_window() {
    // 20 m gaps: the window is 40 m, so the first 40 points have none
    let (x, y, samples) = sampled_circle(80.0, 600, 20);
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &samples);
    assert!(radius[..40].iter().all(Option::is_none));
    assert!(radius[41].is_some());
}

#[test]
fn close_samples_barely_change_a_circle() {
    // iRacing: a sample about every meter
    let (x, y) = circle(80.0, 300);
    let samples: Vec<f64> = (0..300).map(|i| i as f64).collect();
    let radius: Vec<Option<f64>> = turn_radius(&x, &y, 1.0, &samples);
    for r in &radius[10..290] {
        assert!(close(r.unwrap(), 80.0, 0.5), "{r:?}");
    }
}
