// written by Claude: prototype/test_align.py's forward-only and grid tests, plus what numpy did
use super::*;

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

// ---------- forward only ----------

#[test]
fn rows_that_move_forward_are_all_kept() {
    let (keep, events) = forward_only(&[1.0, 2.0, 3.0], &[0.0, 0.1, 0.2], MIN_EVENT_S);
    assert_eq!(keep, vec![0, 1, 2]);
    assert!(events.is_empty());
}

#[test]
fn a_step_back_is_dropped_until_the_car_passes_its_furthest_point() {
    // 10.0 -> 10.2 -> 10.1 (back) -> 10.15 (still behind 10.2) -> 10.3
    let time: Vec<f64> = (0..5).map(|i| i as f64 / 60.0).collect();
    let (keep, _) = forward_only(&[10.0, 10.2, 10.1, 10.15, 10.3], &time, MIN_EVENT_S);
    assert_eq!(keep, vec![0, 1, 4]);
}

#[test]
fn the_same_distance_twice_is_not_forward() {
    let (keep, _) = forward_only(&[1.0, 1.0, 2.0], &[0.0, 0.1, 0.2], MIN_EVENT_S);
    assert_eq!(keep, vec![0, 2]);
}

#[test]
fn a_long_stop_is_an_event_with_where_and_how_long() {
    // stopped at 100 m for 7 s, jittering, then drives on
    let mut time: Vec<f64> = vec![0.0, 0.1];
    let mut distance: Vec<f64> = vec![99.0, 100.0];
    for i in 0..50 {
        time.push(0.2 + 6.9 * i as f64 / 49.0);
        distance.push(100.0 - (i as f64).sin().abs() * 0.1);
    }
    time.push(7.2);
    distance.push(101.0);
    let (_, events) = forward_only(&distance, &time, MIN_EVENT_S);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].distance, 100.0);
    assert!(close(events[0].seconds, 7.1, 1e-9), "{events:?}");
    assert_eq!(events[0].rows, 50);
}

#[test]
fn a_short_jitter_is_not_an_event() {
    // one sample back while slow: dropped, but too short to mark
    let time: Vec<f64> = (0..4).map(|i| i as f64 / 60.0).collect();
    let (keep, events) = forward_only(&[1.0, 1.2, 1.1, 1.3], &time, MIN_EVENT_S);
    assert_eq!(keep, vec![0, 1, 3]);
    assert!(events.is_empty());
}

#[test]
fn a_stop_at_the_end_of_the_lap_is_an_event() {
    let (_, events) = forward_only(
        &[990.0, 995.0, 994.9, 994.95, 994.9],
        &[0.0, 0.1, 2.0, 4.0, 6.0],
        MIN_EVENT_S,
    );
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].distance, 995.0);
    assert!(close(events[0].seconds, 5.9, 1e-9));
    assert_eq!(events[0].rows, 3);
}

#[test]
fn no_rows_keep_nothing() {
    let (keep, events) = forward_only(&[], &[], MIN_EVENT_S);
    assert!(keep.is_empty());
    assert!(events.is_empty());
}

// ---------- the grid ----------

#[test]
fn the_grid_runs_from_0_to_the_track_length_in_steps() {
    let grid: Vec<f64> = grid_for(1000.5, 1.0);
    assert_eq!(grid[0], 0.0);
    assert_eq!(grid[1], 1.0);
    assert_eq!(grid[grid.len() - 1], 1000.5);
    assert_eq!(grid[grid.len() - 2], 1000.0);
    assert_eq!(grid.len(), 1002);
}

#[test]
fn a_whole_number_length_ends_on_a_step() {
    let grid: Vec<f64> = grid_for(1000.0, 1.0);
    assert_eq!(grid.len(), 1001);
    assert_eq!(grid[1000], 1000.0);
    assert_eq!(grid_for(1000.0, 0.5).len(), 2001);
}

#[test]
fn every_grid_point_is_a_whole_number_of_steps() {
    // i x step, not a running sum: no drift after thousands of steps
    let grid: Vec<f64> = grid_for(6929.3, 1.0);
    assert_eq!(grid[6929], 6929.0);
    assert_eq!(grid[6930], 6929.3);
}

// ---------- interp ----------

#[test]
fn interp_draws_straight_lines_between_points() {
    let out: Vec<f64> = interp(
        &[0.0, 0.5, 1.0, 1.25, 2.0],
        &[0.0, 1.0, 2.0],
        &[0.0, 10.0, 30.0],
    );
    assert_eq!(out, vec![0.0, 5.0, 10.0, 15.0, 30.0]);
}

#[test]
fn interp_holds_the_end_values_outside_the_points() {
    let out: Vec<f64> = interp(&[-5.0, 7.0], &[0.0, 1.0], &[3.0, 4.0]);
    assert_eq!(out, vec![3.0, 4.0]);
}

#[test]
fn interp_with_one_point_is_that_value_everywhere() {
    assert_eq!(interp(&[-1.0, 0.0, 9.0], &[2.0], &[7.0]), vec![7.0; 3]);
}

#[test]
fn interp_hits_every_point_exactly() {
    let xs: Vec<f64> = vec![0.3, 1.7, 2.2, 9.1];
    let ys: Vec<f64> = vec![5.5, -1.25, 8.0, 0.125];
    assert_eq!(interp(&xs, &xs, &ys), ys);
}

// ---------- step_at ----------

#[test]
fn step_at_holds_the_last_value_at_or_before() {
    let xs: Vec<f64> = vec![0.0, 10.0, 20.0];
    let ys: Vec<f64> = vec![3.0, 4.0, 5.0];
    let out: Vec<f64> = step_at(&[0.0, 9.99, 10.0, 15.0, 20.0, 25.0], &xs, &ys);
    assert_eq!(out, vec![3.0, 3.0, 4.0, 4.0, 5.0, 5.0]);
}

#[test]
fn step_at_before_the_first_row_is_the_first_value() {
    assert_eq!(step_at(&[-1.0], &[0.0, 1.0], &[3.0, 4.0]), vec![3.0]);
}
