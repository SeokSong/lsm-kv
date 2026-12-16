// written by Claude: prototype/test_align.py's align tests, on the Rust port
use super::*;
use crate::compare::grid::{MIN_EVENT_S, STEP_M, grid_for};
use crate::compare::test_lap::{LENGTH, constant, f1, lap};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn sim(data: &LapData) -> Aligned {
    align(data, Source::Sim, LENGTH, STEP_M, MIN_EVENT_S).unwrap()
}

fn on(data: &LapData, length: f64) -> Aligned {
    align(data, Source::F1, length, STEP_M, MIN_EVENT_S).unwrap()
}

fn set(data: &mut LapData, name: &str, values: Vec<f64>) {
    data.channels
        .iter_mut()
        .find(|s| s.name == name)
        .unwrap()
        .values = values;
}

fn pct(data: &LapData) -> Vec<f64> {
    data.channels
        .iter()
        .find(|s| s.name == "lap_dist_pct")
        .unwrap()
        .values
        .clone()
}

// ---------- the grid and the stretch ----------

#[test]
fn a_lap_is_stretched_to_0_m_and_the_track_length() {
    let aligned: Aligned = sim(&constant(50.0, 60.0, 0.5));
    assert_eq!(aligned.grid[0], 0.0);
    assert_eq!(aligned.grid[aligned.grid.len() - 1], LENGTH);
    assert_eq!(aligned.time[0], 0.0);
    // 1 km at 50 m/s: 20 s, from 0 m to the end
    assert!(
        close(aligned.lap_time(), 20.0, 1e-9),
        "{}",
        aligned.lap_time()
    );
}

#[test]
fn time_counts_from_0_m_not_from_iracings_timing_line() {
    // real laps: time counts from iRacing's timing line, ~0.5 m before 0 m, so the first sample
    // is a bit later than the distance alone says. the grid's time starts at 0 at 0 m anyway
    let mut base: LapData = constant(50.0, 60.0, 0.5);
    base.time = base.time.iter().map(|t| t + 0.03).collect();
    let aligned: Aligned = sim(&base);
    assert_eq!(aligned.time[0], 0.0);
    assert!(close(aligned.lap_time(), 20.0, 1e-9));
    assert!(close(aligned.time[aligned.index_at(500.0)], 10.0, 1e-9));
}

#[test]
fn time_counts_from_0_m_not_from_the_first_sample() {
    // the first sample is 0.5 m past the line: at 50 m/s that's 0.01 s in
    let aligned: Aligned = sim(&constant(50.0, 60.0, 0.5));
    assert!(close(aligned.time[aligned.index_at(500.0)], 10.0, 1e-9));
}

#[test]
fn a_lap_that_starts_at_0_and_ends_at_the_length_is_not_stretched() {
    let data: LapData = lap(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    let aligned: Aligned = sim(&data);
    assert_eq!(aligned.time[0], 0.0);
    assert_eq!(aligned.lap_time(), 20.0);
    assert_eq!(aligned.sample_rows, vec![0, 1, 2]);
}

#[test]
fn fewer_than_2_forward_rows_cannot_be_aligned() {
    let data: LapData = lap(&[0.0, 1.0, 2.0], &[0.5, 0.5, 0.4], &[]);
    let result = align(&data, Source::Sim, LENGTH, STEP_M, MIN_EVENT_S);
    assert!(
        matches!(result, Err(CompareError::TooFewRows)),
        "{result:?}"
    );
}

#[test]
fn a_lap_without_lap_dist_pct_is_refused() {
    let mut data: LapData = lap(&[0.0, 1.0], &[0.0, 1.0], &[]);
    data.channels.retain(|s| s.name != "lap_dist_pct");
    let result = align(&data, Source::Sim, LENGTH, STEP_M, MIN_EVENT_S);
    assert!(matches!(
        result,
        Err(CompareError::MissingChannel("lap_dist_pct"))
    ));
}

// ---------- channels ----------

#[test]
fn continuous_channels_are_interpolated() {
    // speed rising 0 -> 100 along the lap: 50 halfway
    let mut base: LapData = constant(50.0, 60.0, 0.5);
    let speed: Vec<f64> = pct(&base).iter().map(|p| p * 100.0).collect();
    set(&mut base, "speed", speed);
    let aligned: Aligned = sim(&base);
    let at: f64 = aligned.channel("speed").unwrap()[aligned.index_at(500.0)];
    assert!(close(at, 50.0, 0.01), "{at}");
}

#[test]
fn gear_holds_its_last_value_instead_of_blending() {
    // gear 3 for the first half, 4 after: never 3.5
    let mut base: LapData = constant(50.0, 60.0, 0.5);
    let gear: Vec<f64> = pct(&base)
        .iter()
        .map(|p| if *p < 0.5 { 3.0 } else { 4.0 })
        .collect();
    set(&mut base, "gear", gear);
    let aligned: Aligned = sim(&base);
    let gears: &[f64] = aligned.channel("gear").unwrap();
    assert!(gears.iter().all(|g| *g == 3.0 || *g == 4.0));
    assert_eq!(gears[aligned.index_at(499.0)], 3.0);
    assert_eq!(gears[aligned.index_at(501.0)], 4.0);
}

#[test]
fn every_channel_is_on_the_grid() {
    let aligned: Aligned = sim(&constant(50.0, 60.0, 0.5));
    assert_eq!(
        aligned.channels.keys().collect::<Vec<_>>(),
        vec!["gear", "lap_dist_pct", "speed"]
    );
    for values in aligned.channels.values() {
        assert_eq!(values.len(), aligned.grid.len());
    }
}

#[test]
fn the_step_is_one_setting() {
    assert_eq!(STEP_M, 1.0);
    let half: Aligned = align(
        &constant(50.0, 60.0, 0.5),
        Source::Sim,
        LENGTH,
        0.5,
        MIN_EVENT_S,
    )
    .unwrap();
    assert_eq!(half.grid.len(), 2001);
}

// ---------- events ----------

#[test]
fn a_stop_is_an_event_at_its_distance_and_the_time_goes_on() {
    // drives like constant(50), but stops for 7 s at 400 m (position jittering)
    let base: LapData = constant(50.0, 60.0, 0.5);
    let distance: Vec<f64> = pct(&base).iter().map(|p| p * LENGTH).collect();
    let stop: usize = distance.partition_point(|d| *d < 400.0);
    let mut d: Vec<f64> = distance[..stop].to_vec();
    let mut t: Vec<f64> = base.time[..stop].to_vec();
    for i in 0..420 {
        d.push(400.0 - (i as f64).sin().abs() * 0.1);
        t.push(base.time[stop] + i as f64 / 60.0);
    }
    d.extend_from_slice(&distance[stop..]);
    t.extend(base.time[stop..].iter().map(|x| x + 7.0));
    let pct: Vec<f64> = d.iter().map(|x| x / LENGTH).collect();
    let aligned: Aligned = sim(&lap(&t, &pct, &[]));

    assert_eq!(aligned.events.len(), 1);
    assert_eq!(aligned.events[0].distance.round(), 400.0);
    assert!(close(aligned.time[aligned.index_at(390.0)], 7.8, 0.01));
    assert!(close(aligned.time[aligned.index_at(410.0)], 15.2, 0.02));
}

// ---------- F1 laps ----------

#[test]
fn a_lap_goes_on_the_length_it_is_given() {
    // the same lap fraction is the same point: an F1 lap's 1010 m real track on a 1000 m one
    let b: LapData = f1(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    let aligned: Aligned = on(&b, LENGTH);
    assert_eq!(aligned.grid[aligned.grid.len() - 1], LENGTH);
    assert_eq!(aligned.grid.len(), grid_for(LENGTH, STEP_M).len());
    assert!(close(aligned.time[aligned.index_at(500.0)], 10.0, 1e-9));
    assert_eq!(on(&b, 1010.0).grid[on(&b, 1010.0).grid.len() - 1], 1010.0);
}

#[test]
fn the_f1_brake_holds_until_the_next_sample() {
    // on / off: no ramp between a sample that's off and the next that's on
    let b: LapData = f1(
        &[0.0, 10.0, 20.0],
        &[0.0, 0.5, 1.0],
        &[("brake", vec![0.0, 1.0, 0.0])],
    );
    let aligned: Aligned = on(&b, LENGTH);
    let brake: &[f64] = aligned.channel("brake").unwrap();
    assert_eq!(brake[aligned.index_at(250.0)], 0.0);
    assert_eq!(brake[aligned.index_at(499.0)], 0.0);
    assert_eq!(brake[aligned.index_at(750.0)], 1.0);
}

#[test]
fn a_sim_brake_is_still_interpolated() {
    let a: LapData = lap(
        &[0.0, 10.0, 20.0],
        &[0.0, 0.5, 1.0],
        &[("brake", vec![0.0, 1.0, 0.0])],
    );
    let aligned: Aligned = sim(&a);
    assert!(close(
        aligned.channel("brake").unwrap()[aligned.index_at(250.0)],
        0.5,
        1e-9
    ));
}

#[test]
fn an_f1_lap_without_position_times_has_no_map() {
    let b: LapData = f1(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    assert!(on(&b, LENGTH).position.is_empty());
}

#[test]
fn a_sim_lap_puts_lat_and_lon_on_the_grid() {
    let aligned: Aligned = sim(&lap(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]));
    assert_eq!(
        aligned.position.keys().collect::<Vec<_>>(),
        vec!["lat", "lon"]
    );
    assert!(close(
        aligned.position["lat"][aligned.index_at(500.0)],
        50.0005,
        1e-12
    ));
}

#[test]
fn samples_are_the_forward_rows_at_their_distance() {
    // row 2 goes back: not a sample. distances on the length given
    let b: LapData = f1(
        &[0.0, 5.0, 6.0, 10.0, 20.0],
        &[0.1, 0.4, 0.3, 0.5, 0.9],
        &[],
    );
    let aligned: Aligned = on(&b, LENGTH);
    assert_eq!(aligned.sample_rows, vec![0, 1, 3, 4]);
    let expected: [f64; 4] = [100.0, 400.0, 500.0, 900.0];
    for (got, want) in aligned.sample_distance.iter().zip(expected) {
        assert!(close(*got, want, 1e-9));
    }
}

#[test]
fn an_f1_lap_with_x_y_puts_them_on_the_grid_from_their_own_moments() {
    // car data at 0, 10, 20 s over 0..1000 m. x / y rows at 5 s and 15 s = 250 m and 750 m
    let mut b: LapData = f1(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    b.position = vec![
        Series {
            name: "x".into(),
            values: vec![100.0, 300.0],
        },
        Series {
            name: "y".into(),
            values: vec![0.0, 40.0],
        },
        Series {
            name: "z".into(),
            values: vec![0.0, 0.0],
        },
    ];
    b.position_time = vec![5.0, 15.0];
    let aligned: Aligned = on(&b, LENGTH);
    assert_eq!(aligned.position.keys().collect::<Vec<_>>(), vec!["x", "y"]);
    assert!(close(
        aligned.position["x"][aligned.index_at(500.0)],
        200.0,
        1e-9
    ));
    assert!(close(
        aligned.position["y"][aligned.index_at(500.0)],
        20.0,
        1e-9
    ));
    assert_eq!(aligned.position["x"].len(), aligned.grid.len());
}

#[test]
fn index_at_rounds_to_the_nearest_grid_point_and_stays_inside() {
    let aligned: Aligned = sim(&constant(50.0, 60.0, 0.5));
    assert_eq!(aligned.index_at(499.6), 500);
    assert_eq!(aligned.index_at(-3.0), 0);
    assert_eq!(aligned.index_at(5000.0), aligned.grid.len() - 1);
}

#[test]
fn f1_position_rows_that_dont_move_forward_are_dropped() {
    // two x / y rows before the car data starts: both sit at 0 m. only the first counts, or the
    // line from 0 m to 250 m would start at the second one's x
    let mut b: LapData = f1(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    b.position = vec![
        Series {
            name: "x".into(),
            values: vec![999.0, 888.0, 100.0, 300.0],
        },
        Series {
            name: "y".into(),
            values: vec![0.0; 4],
        },
    ];
    b.position_time = vec![-1.0, -0.5, 5.0, 15.0];
    let aligned: Aligned = on(&b, LENGTH);
    // 100 m: 40 % of the way from 999 (0 m) to 100 (250 m)
    assert!(close(
        aligned.position["x"][aligned.index_at(100.0)],
        639.4,
        1e-9
    ));
}

// ---------- moved: back on the grid by where the lap really was ----------

// a lap at 50 m/s whose throttle ramps 0 -> 1 over the km and shifts up at 500 m
fn ramped() -> Aligned {
    let data: LapData = constant(50.0, 60.0, 0.5);
    let mut aligned: Aligned = sim(&data);
    let throttle: Vec<f64> = aligned.grid.iter().map(|d| d / LENGTH).collect();
    let gear: Vec<f64> = aligned
        .grid
        .iter()
        .map(|d| if *d < 500.0 { 3.0 } else { 4.0 })
        .collect();
    aligned.channels.insert(String::from("throttle"), throttle);
    aligned.channels.insert(String::from("gear"), gear);
    aligned
}

#[test]
fn a_lap_10_m_further_on_moves_10_m() {
    let aligned: Aligned = ramped();
    let along: Vec<f64> = aligned.grid.iter().map(|d| d + 10.0).collect();
    let moved: Aligned = aligned.moved(&along, Source::Sim);
    assert_eq!(moved.grid, aligned.grid);
    let throttle: &[f64] = moved.channel("throttle").unwrap();
    // what was at 300 m is at 310 m
    assert!(close(throttle[310], 0.3, 1e-9), "{}", throttle[310]);
    // before its first point: the first value, held
    assert!(close(throttle[5], 0.0, 1e-9));
    // gear holds, no blending: the shift moves to 510 m
    let gear: &[f64] = moved.channel("gear").unwrap();
    assert_eq!((gear[509], gear[510]), (3.0, 4.0));
}

#[test]
fn time_keeps_running_before_the_first_point_and_starts_at_0() {
    // 50 m/s all the way: moved or not, 0.02 s a meter
    let aligned: Aligned = ramped();
    let along: Vec<f64> = aligned.grid.iter().map(|d| d + 10.0).collect();
    let moved: Aligned = aligned.moved(&along, Source::Sim);
    assert_eq!(moved.time[0], 0.0);
    for i in [5, 10, 300, 999] {
        assert!(
            close(moved.time[i], i as f64 / 50.0, 1e-6),
            "{i}: {}",
            moved.time[i]
        );
    }
}

#[test]
fn position_goes_on_straight_before_the_first_point() {
    let aligned: Aligned = ramped();
    let along: Vec<f64> = aligned.grid.iter().map(|d| d + 10.0).collect();
    let moved: Aligned = aligned.moved(&along, Source::Sim);
    let (old, new) = (&aligned.position["lat"], &moved.position["lat"]);
    // a straight line: 10 m before the old start (the test lap holds its first 0.5 m, so
    // within a meter)
    let per_m: f64 = (old[150] - old[50]) / 100.0;
    assert!(close(new[0], old[0] - 10.0 * per_m, per_m.abs()));
    assert!(new[0] != old[0]);
    assert!(close(new[110], old[100], 1e-9));
}

#[test]
fn samples_and_events_move_with_the_lap() {
    let mut aligned: Aligned = ramped();
    aligned.events = vec![Event {
        distance: 400.0,
        seconds: 2.0,
        rows: 9,
    }];
    let along: Vec<f64> = aligned.grid.iter().map(|d| d + 10.0).collect();
    let moved: Aligned = aligned.moved(&along, Source::Sim);
    assert!(close(moved.events[0].distance, 410.0, 1e-9));
    assert_eq!((moved.events[0].seconds, moved.events[0].rows), (2.0, 9));
    assert!(close(
        moved.sample_distance[100],
        aligned.sample_distance[100] + 10.0,
        1e-9
    ));
    assert_eq!(moved.sample_rows, aligned.sample_rows);
}

#[test]
fn points_that_go_backwards_along_are_dropped() {
    // one point sits behind the one before it (a bad nearest point): no panic, the rest holds
    let aligned: Aligned = ramped();
    let mut along: Vec<f64> = aligned.grid.clone();
    along[300] = 250.0;
    let moved: Aligned = aligned.moved(&along, Source::Sim);
    let throttle: &[f64] = moved.channel("throttle").unwrap();
    assert!(close(throttle[300], 0.3, 1e-9), "{}", throttle[300]);
    assert!(close(throttle[600], 0.6, 1e-9));
}

#[test]
fn an_along_that_never_moves_leaves_the_lap_as_it_was() {
    let aligned: Aligned = ramped();
    let along: Vec<f64> = vec![5.0; aligned.grid.len()];
    assert_eq!(aligned.moved(&along, Source::Sim), aligned);
}

// ---------- smoothed_along ----------

#[test]
fn a_steady_offset_stays() {
    let along: Vec<f64> = (0..1000).map(|i| i as f64 + 20.0).collect();
    let smooth: Vec<f64> = smoothed_along(&along, 1.0);
    assert!(smooth.iter().zip(&along).all(|(a, b)| close(*a, *b, 1e-9)));
}

#[test]
fn wobble_is_averaged_out() {
    // +-3 m every other point around a 20 m offset
    let along: Vec<f64> = (0..1000)
        .map(|i| i as f64 + 20.0 + if i % 2 == 0 { 3.0 } else { -3.0 })
        .collect();
    let smooth: Vec<f64> = smoothed_along(&along, 1.0);
    for i in [0, 500, 999] {
        assert!(close(smooth[i], i as f64 + 20.0, 0.1), "{i}: {}", smooth[i]);
    }
}

#[test]
fn a_slow_drift_is_kept() {
    // 8 m off at the start, 35 m at the end (Spa's spread)
    let off = |i: usize| 8.0 + 27.0 * i as f64 / 999.0;
    let along: Vec<f64> = (0..1000).map(|i| i as f64 + off(i)).collect();
    let smooth: Vec<f64> = smoothed_along(&along, 1.0);
    // a straight drift averages to itself away from the ends
    for i in [200, 500, 800] {
        assert!(close(smooth[i], i as f64 + off(i), 1e-6), "{i}");
    }
}

#[test]
fn the_window_is_in_meters() {
    // half-meter steps: ALONG_SMOOTH_M is 200 points each side, a constant offset still stays
    let along: Vec<f64> = (0..1000).map(|i| i as f64 * 0.5 + 7.0).collect();
    let smooth: Vec<f64> = smoothed_along(&along, 0.5);
    assert!(close(smooth[600], 307.0, 1e-9), "{}", smooth[600]);
}

// ---------- extended ----------

#[test]
fn extended_goes_on_at_the_ends_pace() {
    // 2 per meter, from 100 m to 200 m
    let xs: Vec<f64> = (100..=200).map(f64::from).collect();
    let ys: Vec<f64> = xs.iter().map(|x| 2.0 * x).collect();
    let out: Vec<f64> = extended(&[0.0, 150.0, 250.0], &xs, &ys);
    assert_eq!(out, vec![0.0, 300.0, 500.0]);
}
