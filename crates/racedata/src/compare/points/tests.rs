// written by Claude: delta (VRS's sign), to_xy, and app.py's corners / braking / nearest
// (prototype/test_braking.py's nearest test)
use super::*;
use crate::compare::Source;
use crate::compare::align::align;
use crate::compare::grid::{MIN_EVENT_S, STEP_M};
use crate::compare::test_lap::{LENGTH, constant, f1};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn aligned(speed: f64) -> Aligned {
    align(
        &constant(speed, 60.0, 0.5),
        Source::Sim,
        LENGTH,
        STEP_M,
        MIN_EVENT_S,
    )
    .unwrap()
}

// ---------- delta ----------

#[test]
fn delta_is_positive_when_the_target_is_behind() {
    // target at 40 m/s, comparison at 50 m/s: the target gets everywhere later, 25 - 20 = 5 s
    let d: Vec<f64> = delta(&aligned(40.0), &aligned(50.0)).unwrap();
    assert_eq!(d[0], 0.0);
    assert!(d[1..].iter().all(|x| *x > 0.0));
    assert!(close(d[d.len() - 1], 5.0, 1e-9));
}

#[test]
fn delta_is_negative_when_the_target_is_ahead() {
    let d: Vec<f64> = delta(&aligned(50.0), &aligned(40.0)).unwrap();
    assert!(close(d[d.len() - 1], -5.0, 1e-9));
}

#[test]
fn laps_on_different_grids_have_no_delta() {
    let other: Aligned = align(
        &constant(50.0, 60.0, 0.5),
        Source::Sim,
        2000.0,
        STEP_M,
        MIN_EVENT_S,
    )
    .unwrap();
    assert!(matches!(
        delta(&aligned(50.0), &other),
        Err(CompareError::DifferentGrids)
    ));
}

#[test]
fn an_f1_lap_and_a_sim_lap_compare_on_the_targets_length() {
    let target: Aligned = aligned(50.0); // 20 s
    let b = f1(&[0.0, 9.0, 18.0], &[0.0, 0.5, 1.0], &[]);
    let comparison: Aligned = align(&b, Source::F1, LENGTH, STEP_M, MIN_EVENT_S).unwrap();
    let d: Vec<f64> = delta(&target, &comparison).unwrap();
    // the F1 lap is 2 s quicker: the target is 2 s behind
    assert!(close(d[d.len() - 1], 2.0, 0.01));
}

// ---------- the map ----------

#[test]
fn to_xy_is_meters_east_and_north() {
    // 0.001 degrees of latitude is ~111 m everywhere. of longitude, 111 m x cos(latitude)
    let (x, y) = to_xy(&[50.001], &[5.001], 50.0, 5.0);
    assert!(close(y[0], 111.2, 0.1), "{}", y[0]);
    assert!(
        close(x[0], 111.2 * 50f64.to_radians().cos(), 0.1),
        "{}",
        x[0]
    );
    let (x, y) = to_xy(&[50.0], &[5.0], 50.0, 5.0);
    assert_eq!((x[0], y[0]), (0.0, 0.0));
}

// ---------- corners ----------

// a speed trace in m/s on a 1 m grid: 80 m/s, with a dip to `low` at each of `at`
fn dips(len: usize, at: &[usize], low: f64) -> Vec<f64> {
    (0..len)
        .map(|i| {
            at.iter()
                .map(|c| {
                    let away: f64 = (i as f64 - *c as f64).abs();
                    if away < 100.0 {
                        low + (80.0 - low) * away / 100.0
                    } else {
                        80.0
                    }
                })
                .fold(80.0, f64::min)
        })
        .collect()
}

#[test]
fn a_corner_is_the_slowest_point_around() {
    let speed: Vec<f64> = dips(2000, &[500, 1400], 30.0);
    assert_eq!(corners(&speed, 1.0, 0.0, 2000.0), vec![500, 1400]);
}

#[test]
fn a_dip_smaller_than_the_minimum_drop_is_no_corner() {
    // 80 -> 75 m/s is 18 km/h, under 25
    let speed: Vec<f64> = dips(2000, &[500], 75.0);
    assert!(corners(&speed, 1.0, 0.0, 2000.0).is_empty());
}

#[test]
fn corners_only_between_from_and_to() {
    let speed: Vec<f64> = dips(2000, &[500, 1400], 30.0);
    assert_eq!(corners(&speed, 1.0, 1000.0, 2000.0), vec![1400]);
    assert!(corners(&[], 1.0, 0.0, 10.0).is_empty());
}

#[test]
fn a_flat_bottom_counts_once() {
    // the same lowest speed for 40 m: one corner, at its first point
    let mut speed: Vec<f64> = vec![80.0; 1000];
    for value in speed.iter_mut().take(540).skip(500) {
        *value = 30.0;
    }
    assert_eq!(corners(&speed, 1.0, 0.0, 1000.0), vec![500]);
}

// ---------- braking ----------

#[test]
fn a_braking_point_is_where_the_pedal_goes_past_20_percent() {
    let brake: Vec<f64> = vec![0.0, 0.1, 0.25, 0.9, 0.3, 0.1, 0.0, 0.2, 0.5];
    assert_eq!(braking_points(&brake, 0, 8), vec![2, 7]);
}

#[test]
fn braking_already_on_at_the_start_is_not_a_point() {
    let brake: Vec<f64> = vec![0.8, 0.9, 0.1, 0.5];
    assert_eq!(braking_points(&brake, 0, 3), vec![3]);
    assert_eq!(braking_points(&brake, 1, 2), Vec::<usize>::new());
}

// ---------- nearest (test_braking.py) ----------

#[test]
fn nearest_is_the_closest_within_the_window() {
    assert_eq!(
        nearest(1000.0, &[900.0, 1015.0, 1200.0], BRAKE_PAIR_M),
        Some(1015.0)
    );
    assert_eq!(
        nearest(1000.0, &[1000.0 + BRAKE_PAIR_M + 1.0], BRAKE_PAIR_M),
        None
    );
    assert_eq!(nearest(1000.0, &[], BRAKE_PAIR_M), None);
}

#[test]
fn nearest_takes_the_first_of_two_equally_close() {
    assert_eq!(nearest(1000.0, &[990.0, 1010.0], BRAKE_PAIR_M), Some(990.0));
}
