// written by Claude: the top bar's numbers (VRS "T3-6 0.111s")
use super::*;
use crate::compare::Source;
use crate::compare::align::align;
use crate::compare::grid::{MIN_EVENT_S, STEP_M};
use crate::compare::test_lap::{LENGTH, constant, lap};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn aligned(data: &crate::read::LapData) -> Aligned {
    align(data, Source::Sim, LENGTH, STEP_M, MIN_EVENT_S).unwrap()
}

fn line(name: &str, start: f64) -> SegmentLine {
    SegmentLine {
        name: name.to_string(),
        start,
    }
}

#[test]
fn the_tracks_segments_come_first() {
    let lines: Vec<SegmentLine> = vec![line("S0", 0.0), line("T1", 0.2)];
    assert_eq!(segment_lines(&lines, &[0.3, 0.7]), lines);
}

#[test]
fn without_track_segments_the_key_sectors_are_s1_s2_s3() {
    assert_eq!(
        segment_lines(&[], &[0.3, 0.7]),
        vec![line("S1", 0.0), line("S2", 0.3), line("S3", 0.7)]
    );
    assert_eq!(segment_lines(&[], &[]), vec![line("S1", 0.0)]);
}

#[test]
fn each_segment_runs_to_the_next_and_the_last_to_the_line() {
    let target: Aligned = aligned(&constant(50.0, 60.0, 0.5));
    let lines: Vec<SegmentLine> = vec![line("A", 0.0), line("B", 0.25), line("C", 0.6)];
    let times: Vec<SegmentTime> = segment_times(&lines, LENGTH, &target, &target);
    let edges: Vec<(f64, f64)> = times.iter().map(|t| (t.start_m, t.end_m)).collect();
    assert_eq!(edges, vec![(0.0, 250.0), (250.0, 600.0), (600.0, 1000.0)]);
    // 50 m/s: 5 s, 7 s, 8 s
    let spent: Vec<f64> = times.iter().map(|t| t.target).collect();
    for (got, want) in spent.iter().zip([5.0, 7.0, 8.0]) {
        assert!(close(*got, want, 1e-9), "{spent:?}");
    }
}

#[test]
fn the_difference_is_target_minus_comparison() {
    // the target is slow (25 m/s) in the first half only, then both do 50 m/s
    let target_lap = lap(&[0.0, 20.0, 30.0], &[0.0, 0.5, 1.0], &[]);
    let comparison_lap = lap(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    let (t, c) = (aligned(&target_lap), aligned(&comparison_lap));
    let times: Vec<SegmentTime> =
        segment_times(&[line("S1", 0.0), line("S2", 0.5)], LENGTH, &t, &c);
    assert!(close(times[0].difference, 10.0, 1e-9), "{times:?}");
    assert!(close(times[1].difference, 0.0, 1e-9));
    assert_eq!(times[0].name, "S1");
}

#[test]
fn the_segments_add_up_to_the_full_track() {
    let t: Aligned = aligned(&lap(&[0.0, 7.0, 13.0, 31.0], &[0.0, 0.2, 0.55, 1.0], &[]));
    let c: Aligned = aligned(&constant(50.0, 60.0, 0.5));
    let lines: Vec<SegmentLine> = vec![line("a", 0.0), line("b", 0.33), line("c", 0.9)];
    let times: Vec<SegmentTime> = segment_times(&lines, LENGTH, &t, &c);
    let full: SegmentTime = full_track(LENGTH, &t, &c);
    assert_eq!(full.name, "Full track");
    assert_eq!((full.start_m, full.end_m), (0.0, LENGTH));
    assert!(close(full.target, 31.0, 1e-9));
    let sum: f64 = times.iter().map(|s| s.difference).sum();
    assert!(close(sum, full.difference, 1e-9));
}
