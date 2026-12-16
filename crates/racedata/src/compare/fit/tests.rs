// written by Claude: the transition layer on a made-up track whose answer is known: a loop,
// turned / shifted / flipped / slid along, and a real line difference that must survive the fit
use super::*;
use crate::compare::line::line_distance;

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

// a ~2.3 km lap with bends of different sizes, a point every ~1 m
fn track() -> (Vec<f64>, Vec<f64>) {
    let n: usize = 2300;
    let t = |i: usize| i as f64 / n as f64 * std::f64::consts::TAU;
    let x: Vec<f64> = (0..n)
        .map(|i| 400.0 * t(i).cos() + 60.0 * (3.0 * t(i)).cos())
        .collect();
    let y: Vec<f64> = (0..n)
        .map(|i| 250.0 * t(i).sin() + 40.0 * (2.0 * t(i)).sin())
        .collect();
    (x, y)
}

// turned by degrees around (0, 0), then shifted
fn moved(x: &[f64], y: &[f64], degrees: f64, dx: f64, dy: f64) -> (Vec<f64>, Vec<f64>) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    x.iter()
        .zip(y)
        .map(|(x, y)| (cos * x - sin * y + dx, sin * x + cos * y + dy))
        .unzip()
}

fn max_gap(ax: &[f64], ay: &[f64], bx: &[f64], by: &[f64]) -> f64 {
    ax.iter()
        .zip(ay)
        .zip(bx.iter().zip(by))
        .map(|((ax, ay), (bx, by))| (ax - bx).hypot(ay - by))
        .fold(0.0, f64::max)
}

#[test]
fn a_turned_and_shifted_line_goes_back_onto_the_fixed_one() {
    let (x, y) = track();
    let (mx, my) = moved(&x, &y, 30.0, 1500.0, -800.0);
    let Fitted {
        x: fx, y: fy, fit, ..
    } = fit_onto(&x, &y, &mx, &my, 1.0).unwrap();
    assert!(close(fit.rotation_deg, -30.0, 1e-6), "{fit:?}");
    assert!(!fit.mirrored);
    assert!(fit.rms_m < 1e-6, "{fit:?}");
    assert!(max_gap(&x, &y, &fx, &fy) < 1e-6);
}

#[test]
fn a_flipped_line_is_found_and_flipped_back() {
    let (x, y) = track();
    let (mx, my) = moved(
        &x,
        &y.iter().map(|v| -v).collect::<Vec<f64>>(),
        -75.0,
        20.0,
        300.0,
    );
    let Fitted {
        x: fx, y: fy, fit, ..
    } = fit_onto(&x, &y, &mx, &my, 1.0).unwrap();
    assert!(fit.mirrored, "{fit:?}");
    assert!(max_gap(&x, &y, &fx, &fy) < 1e-6);
}

#[test]
fn a_line_slid_along_the_track_still_fits() {
    // the same line, but each point 15 m further on (lap fractions that disagree, like OpenF1's),
    // then turned and shifted. pairing by index alone leaves it off, the nearest-point rounds fix it
    let (x, y) = track();
    let n: usize = x.len();
    let sx: Vec<f64> = (0..n).map(|i| x[(i + 15) % n]).collect();
    let sy: Vec<f64> = (0..n).map(|i| y[(i + 15) % n]).collect();
    let (mx, my) = moved(&sx, &sy, 12.0, -400.0, 90.0);
    let Fitted { fit, along, .. } = fit_onto(&x, &y, &mx, &my, 1.0).unwrap();
    assert!(close(fit.rotation_deg, -12.0, 0.2), "{fit:?}");
    assert!(fit.rms_m < 0.5, "{fit:?}");
    // and it says where each point really is: 15 m further on
    for i in [0, 500, 1500, n - 1] {
        assert!(close(along[i], i as f64 + 15.0, 1.0), "{i}: {}", along[i]);
    }
}

#[test]
fn along_is_not_wrapped_at_the_start() {
    // each point 10 m back: the first ones sit before the fixed line's start, below 0
    let (x, y) = track();
    let n: usize = x.len();
    let sx: Vec<f64> = (0..n).map(|i| x[(i + n - 10) % n]).collect();
    let sy: Vec<f64> = (0..n).map(|i| y[(i + n - 10) % n]).collect();
    let Fitted { along, .. } = fit_onto(&x, &y, &sx, &sy, 1.0).unwrap();
    assert!(close(along[0], -10.0, 0.5), "{}", along[0]);
    assert!(close(along[5], -5.0, 0.5), "{}", along[5]);
    assert!(close(along[n / 2], (n / 2) as f64 - 10.0, 0.5));
}

#[test]
fn along_is_in_meters() {
    // half-meter steps: point i is at i / 2 m
    let (x, y) = track();
    let Fitted { along, .. } = fit_onto(&x, &y, &x, &y, 0.5).unwrap();
    assert!(close(along[1000], 500.0, 1e-6), "{}", along[1000]);
}

#[test]
fn a_real_line_difference_survives_the_fit() {
    // the other car drives 2 m further left for 120 m, the rest the same: after the fit the line
    // distance there is still ~2 m, and ~0 elsewhere
    let (x, y) = track();
    let n: usize = x.len();
    let (mut ox, mut oy) = (x.clone(), y.clone());
    for i in 900..1020 {
        let (dx, dy) = (x[i + 1] - x[i - 1], y[i + 1] - y[i - 1]);
        let length: f64 = dx.hypot(dy);
        // left of the direction of travel: (-dy, dx)
        ox[i] = x[i] - 2.0 * dy / length;
        oy[i] = y[i] + 2.0 * dx / length;
    }
    let (mx, my) = moved(&ox, &oy, 45.0, 700.0, 700.0);
    let Fitted { x: fx, y: fy, .. } = fit_onto(&x, &y, &mx, &my, 1.0).unwrap();
    let d: Vec<f64> = line_distance(&x, &y, &fx, &fy);
    assert!(close(d[960], 2.0, 0.2), "{}", d[960]);
    assert!(close(d[300], 0.0, 0.2), "{}", d[300]);
    assert!(close(d[n - 300], 0.0, 0.2), "{}", d[n - 300]);
}

#[test]
fn no_line_or_lines_of_different_lengths_have_no_fit() {
    assert!(fit_onto(&[], &[], &[], &[], 1.0).is_none());
    assert!(fit_onto(&[0.0, 1.0], &[0.0, 0.0], &[0.0], &[0.0], 1.0).is_none());
}
