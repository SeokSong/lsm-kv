// written by Claude from md/OPENF1.md "Laps", "Lap distance", "Sectors": the code in laps.rs has
// to pass these. the saved session: Verstappen, Spa 2023 qualifying, laps 12 (pit out), 13, 21 (pole)
use super::*;
use crate::openf1::time::parse_date;
use crate::openf1::types::CachedSession;
use std::path::Path;

// Spa's official F1 lines (tracks.toml)
const SPA: [f64; 2] = [0.3231, 0.7244];

fn session() -> CachedSession {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    CachedSession::load(&root, 9135, 1).unwrap()
}

fn date(text: &str) -> i64 {
    parse_date(text).unwrap()
}

fn lap(laps: &[F1Lap], number: u16) -> &F1Lap {
    laps.iter().find(|lap| lap.number == number).unwrap()
}

// ---------- where a lap starts and ends ----------

#[test]
fn every_lap_with_a_start_is_a_lap() {
    let laps: Vec<F1Lap> = split_laps(&session());
    let numbers: Vec<u16> = laps.iter().map(|lap| lap.number).collect();
    assert_eq!(numbers, vec![12, 13, 21]);
}

#[test]
fn a_lap_starts_at_its_date_start() {
    let laps: Vec<F1Lap> = split_laps(&session());
    assert_eq!(
        lap(&laps, 21).start_us,
        date("2023-07-28T16:14:44.730000+00:00")
    );
}

#[test]
fn a_pit_out_lap_ends_where_the_next_lap_starts_not_after_its_duration() {
    // lap 12: date_start + 152.367 s would run 21.5 s into lap 13 (the duration counts the
    // time in the garage). the next lap's start is a real line crossing
    let laps: Vec<F1Lap> = split_laps(&session());
    assert_eq!(lap(&laps, 12).end_us, lap(&laps, 13).start_us);
}

#[test]
fn a_lap_ends_after_its_duration_when_the_next_lap_starts_later() {
    // lap 13 then lap 21: the saved data skips 14-20, so lap 13 ends by its own duration
    let laps: Vec<F1Lap> = split_laps(&session());
    let thirteen: &F1Lap = lap(&laps, 13);
    assert_eq!(thirteen.end_us - thirteen.start_us, 123_027_000);
}

#[test]
fn the_last_lap_ends_after_its_duration() {
    let laps: Vec<F1Lap> = split_laps(&session());
    let pole: &F1Lap = lap(&laps, 21);
    assert_eq!(pole.end_us - pole.start_us, 106_168_000);
}

// ---------- flags and official times ----------

#[test]
fn the_pole_lap_is_complete_with_its_official_times() {
    let laps: Vec<F1Lap> = split_laps(&session());
    let pole: &F1Lap = lap(&laps, 21);
    assert!(pole.complete);
    assert!(!pole.pit_out);
    assert_eq!(pole.lap_time, Some(106.168));
    assert_eq!(pole.sector_times, Some(vec![31.204, 45.697, 29.267]));
}

#[test]
fn a_pit_out_lap_is_not_complete_and_has_no_lap_time() {
    // its official duration counts the garage: not a lap time anyone would compare
    let laps: Vec<F1Lap> = split_laps(&session());
    let pit_out: &F1Lap = lap(&laps, 12);
    assert!(pit_out.pit_out);
    assert!(!pit_out.complete);
    assert_eq!(pit_out.lap_time, None);
    // the official sector times are kept: the official cut uses them
    assert_eq!(pit_out.sector_times, Some(vec![53.994, 60.695, 37.678]));
}

#[test]
fn a_lap_without_a_duration_runs_to_the_next_start_and_is_not_complete() {
    let mut edited: CachedSession = session();
    edited.laps[1].lap_duration = None; // lap 13
    let laps: Vec<F1Lap> = split_laps(&edited);
    let thirteen: &F1Lap = lap(&laps, 13);
    assert_eq!(thirteen.end_us, lap(&laps, 21).start_us);
    assert!(!thirteen.complete);
    assert_eq!(thirteen.lap_time, None);
}

#[test]
fn a_lap_missing_a_sector_time_is_not_complete() {
    let mut edited: CachedSession = session();
    edited.laps[2].duration_sector_2 = None; // lap 21
    let laps: Vec<F1Lap> = split_laps(&edited);
    let pole: &F1Lap = lap(&laps, 21);
    assert!(!pole.complete);
    assert_eq!(pole.sector_times, None);
}

#[test]
fn a_lap_without_a_start_is_skipped() {
    let mut edited: CachedSession = session();
    edited.laps[1].date_start = None; // lap 13
    let laps: Vec<F1Lap> = split_laps(&edited);
    let numbers: Vec<u16> = laps.iter().map(|lap| lap.number).collect();
    assert_eq!(numbers, vec![12, 21]);
    // lap 12 now ends at the next lap that has a start, or by its duration, whichever is first
    let twelve: &F1Lap = lap(&laps, 12);
    assert_eq!(twelve.end_us - twelve.start_us, 152_367_000);
}

// ---------- the samples of a lap ----------

#[test]
fn a_lap_has_every_sample_from_its_start_to_its_end() {
    let session: CachedSession = session();
    for lap in split_laps(&session) {
        for (i, &t) in session.car_us.iter().enumerate() {
            let inside: bool = t >= lap.start_us && t < lap.end_us;
            assert_eq!(
                lap.car_rows.contains(&i),
                inside,
                "lap {} car row {i}",
                lap.number
            );
        }
        for (i, &t) in session.location_us.iter().enumerate() {
            let inside: bool = t >= lap.start_us && t < lap.end_us;
            assert_eq!(
                lap.location_rows.contains(&i),
                inside,
                "lap {} location row {i}",
                lap.number
            );
        }
    }
}

#[test]
fn sample_counts_of_the_saved_laps() {
    // ~3.8 Hz: measured with python on the saved files
    let laps: Vec<F1Lap> = split_laps(&session());
    assert_eq!(lap(&laps, 12).car_rows.len(), 465);
    assert_eq!(lap(&laps, 13).car_rows.len(), 446);
    assert_eq!(lap(&laps, 21).car_rows.len(), 404);
}

// ---------- lap distance ----------

#[test]
fn the_lap_fraction_has_one_value_per_sample_and_goes_from_0_to_1() {
    for lap in split_laps(&session()) {
        assert_eq!(lap.pct.len(), lap.car_rows.len());
        assert!(
            lap.pct.windows(2).all(|pair| pair[0] <= pair[1]),
            "lap {}",
            lap.number
        );
        assert!(
            lap.pct[0] >= 0.0 && lap.pct[0] < 0.01,
            "lap {}: {}",
            lap.number,
            lap.pct[0]
        );
        let last: f64 = *lap.pct.last().unwrap();
        assert!(last > 0.99 && last <= 1.0, "lap {}: {last}", lap.number);
    }
}

#[test]
fn lap_fraction_from_speed_and_time() {
    // 4 samples at a steady 180 km/h (50 m/s), 1 s apart, the lap from 0.5 s before the first
    // to 0.5 s after the last: 4 s of driving, the samples at 0.5, 1.5, 2.5, 3.5 s
    let sample = |date: &str| CarSample {
        date: date.to_string(),
        speed: 180.0,
        throttle: 100.0,
        brake: 0.0,
        n_gear: 7,
        rpm: 11000.0,
        drs: 0,
    };
    let car: Vec<CarSample> = (0..4).map(|_| sample("")).collect();
    let times: Vec<i64> = vec![500_000, 1_500_000, 2_500_000, 3_500_000];
    let pct: Vec<f64> = lap_fraction(&car, &times, 0, 4_000_000);
    let expected: [f64; 4] = [0.125, 0.375, 0.625, 0.875];
    for (got, want) in pct.iter().zip(expected) {
        assert!((got - want).abs() < 1e-12, "{pct:?}");
    }
}

#[test]
fn lap_fraction_follows_speed_not_time() {
    // first second at 100 km/h, then 300 km/h: the second half of the time covers more ground
    let sample = |speed: f64| CarSample {
        date: String::new(),
        speed,
        throttle: 0.0,
        brake: 0.0,
        n_gear: 3,
        rpm: 0.0,
        drs: 0,
    };
    let car: Vec<CarSample> = vec![sample(100.0), sample(100.0), sample(300.0), sample(300.0)];
    let times: Vec<i64> = vec![0, 1_000_000, 2_000_000, 3_000_000];
    let pct: Vec<f64> = lap_fraction(&car, &times, 0, 3_000_000);
    // distances 0, 100/3.6, 100/3.6 + 200/3.6, 100/3.6 + 200/3.6 + 300/3.6 = 600/3.6 in all
    assert_eq!(pct[0], 0.0);
    assert!((pct[1] - 100.0 / 600.0).abs() < 1e-12, "{pct:?}");
    assert!((pct[2] - 300.0 / 600.0).abs() < 1e-12, "{pct:?}");
    assert!((pct[3] - 1.0).abs() < 1e-12, "{pct:?}");
}

// ---------- the two sector cuts ----------

#[test]
fn sector_of_a_time() {
    let starts: Vec<i64> = vec![100, 200];
    assert_eq!(sector_of(99, &starts), 1);
    assert_eq!(sector_of(100, &starts), 2); // a sector starts at its line
    assert_eq!(sector_of(199, &starts), 2);
    assert_eq!(sector_of(200, &starts), 3);
    assert_eq!(sector_of(1_000, &starts), 3);
}

#[test]
fn official_cut_on_a_normal_lap_is_start_plus_the_sector_times() {
    // counted back from the end, it lands where counting forward from the start does
    let session: CachedSession = session();
    let laps: Vec<F1Lap> = split_laps(&session);
    let pole: &F1Lap = lap(&laps, 21);
    let starts: Vec<i64> = sector_starts(pole, &session.car_us, SectorCut::Official, &SPA);
    assert_eq!(starts.len(), 2);
    assert!(
        (starts[0] - (pole.start_us + 31_204_000)).abs() <= 1_000,
        "{starts:?}"
    );
    assert!(
        (starts[1] - (pole.start_us + 31_204_000 + 45_697_000)).abs() <= 1_000,
        "{starts:?}"
    );
}

#[test]
fn official_cut_on_a_pit_out_lap_counts_back_from_the_end() {
    // lap 12 ends at lap 13's start. S3 = end - 37.678 s, S2 = S3 - 60.695 s. counting forward
    // from date_start would be 21.5 s late (the garage time in its duration)
    let session: CachedSession = session();
    let laps: Vec<F1Lap> = split_laps(&session);
    let twelve: &F1Lap = lap(&laps, 12);
    let starts: Vec<i64> = sector_starts(twelve, &session.car_us, SectorCut::Official, &SPA);
    assert_eq!(starts[1], twelve.end_us - 37_678_000);
    assert_eq!(starts[0], twelve.end_us - 37_678_000 - 60_695_000);
    let forward: i64 = twelve.start_us + 53_994_000;
    assert!(
        (forward - starts[0]) > 20_000_000,
        "{}",
        forward - starts[0]
    );
}

#[test]
fn lines_cut_is_where_the_lap_fraction_passes_each_line() {
    let session: CachedSession = session();
    let laps: Vec<F1Lap> = split_laps(&session);
    let pole: &F1Lap = lap(&laps, 21);
    let starts: Vec<i64> = sector_starts(pole, &session.car_us, SectorCut::Lines, &SPA);
    let times: &[i64] = &session.car_us[pole.car_rows.clone()];
    for (start, line) in starts.iter().zip(SPA) {
        // the samples either side of the crossing: before it below the line, at or after it at
        // or past the line
        let k: usize = times.partition_point(|t| t < start);
        assert!(pole.pct[k - 1] < line && pole.pct[k] >= line, "line {line}");
    }
}

#[test]
fn both_cuts_agree_on_the_pole_lap_to_within_a_sample() {
    // measured (scripts/openf1_cut_compare.py): lap 21's official boundaries are 4-5 m from the
    // lines. at ~3.8 Hz no more than one sample per boundary may land in another sector
    let session: CachedSession = session();
    let laps: Vec<F1Lap> = split_laps(&session);
    let pole: &F1Lap = lap(&laps, 21);
    let official: Vec<i64> = sector_starts(pole, &session.car_us, SectorCut::Official, &SPA);
    let lines: Vec<i64> = sector_starts(pole, &session.car_us, SectorCut::Lines, &SPA);
    let times: &[i64] = &session.car_us[pole.car_rows.clone()];
    let moved: usize = times
        .iter()
        .filter(|t| sector_of(**t, &official) != sector_of(**t, &lines))
        .count();
    assert!(moved <= 2, "{moved} samples in a different sector");
    for (a, b) in official.iter().zip(&lines) {
        assert!(
            (a - b).abs() < 300_000,
            "boundaries {a} vs {b} more than 0.3 s apart"
        );
    }
}

#[test]
fn official_cut_falls_back_to_the_lines_without_sector_times() {
    let mut edited: CachedSession = session();
    edited.laps[2].duration_sector_1 = None; // lap 21
    let laps: Vec<F1Lap> = split_laps(&edited);
    let pole: &F1Lap = lap(&laps, 21);
    assert_eq!(
        sector_starts(pole, &edited.car_us, SectorCut::Official, &SPA),
        sector_starts(pole, &edited.car_us, SectorCut::Lines, &SPA)
    );
}

#[test]
fn a_line_never_reached_starts_at_the_end_of_the_lap() {
    // a lap cut short: its lap fraction never reaches a line past 1
    let session: CachedSession = session();
    let laps: Vec<F1Lap> = split_laps(&session);
    let pole: &F1Lap = lap(&laps, 21);
    let starts: Vec<i64> = sector_starts(pole, &session.car_us, SectorCut::Lines, &[0.5, 1.5]);
    assert_eq!(starts[1], pole.end_us);
}
