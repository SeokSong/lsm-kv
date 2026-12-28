// written by Claude: compare() on made-up laps, on real imports (the synthetic .ibt session and
// Verstappen's saved OpenF1 lap), and the golden test: the Rust port must give the Python
// prototype's numbers (testdata/compare/golden.json, made by scripts/golden-compare.sh)
use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::TempDir;

use super::test_lap::{LENGTH, constant, input, lap};
use super::*;
use crate::ibt::IbtFile;
use crate::ibt::test_file::full_session;
use crate::import::import_file;
use crate::import::metadata::SessionMeta;
use crate::openf1::import::import_openf1;
use crate::read::{F1Entry, list_f1, list_sessions, read_f1_lap, read_lap};
use lsm_kv::config::Config;
use lsm_kv::store::Store;

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

// ---------- made-up laps ----------

#[test]
fn a_lap_against_itself_is_refused() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    assert!(matches!(
        compare(&a, &a.clone()),
        Err(CompareError::SameLap)
    ));
}

#[test]
fn any_other_pair_compares_even_two_laps_of_one_session() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let b: LapInput = input(Source::Sim, 2, constant(40.0, 60.0, 0.5));
    let result: Comparison = compare(&a, &b).unwrap();
    assert!(close(result.full_track.difference, -5.0, 1e-9));
    assert!(close(result.delta[result.delta.len() - 1], -5.0, 1e-9));
    assert_eq!(result.target.label, "test, lap 1");
    assert_eq!(result.comparison.label, "test, lap 2");
}

#[test]
fn both_laps_go_on_the_targets_length() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let mut b: LapInput = input(
        Source::F1,
        21,
        lap(&[0.0, 9.0, 18.0], &[0.0, 0.5, 1.0], &[]),
    );
    b.track_length_m = 1010.0;
    let result: Comparison = compare(&a, &b).unwrap();
    assert_eq!(result.track_length_m, LENGTH);
    assert_eq!(result.grid.len(), 1001);
    assert_eq!(result.comparison.time.len(), 1001);
    assert_eq!(result.delta.len(), 1001);
    // the comparison is 2 s quicker
    assert!(close(result.full_track.difference, 2.0, 0.01));
}

#[test]
fn without_track_segments_the_bar_is_the_key_sectors() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let b: LapInput = input(Source::Sim, 2, constant(40.0, 60.0, 0.5));
    let result: Comparison = compare(&a, &b).unwrap();
    let names: Vec<&str> = result.segments.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["S1", "S2", "S3"]);
    assert_eq!(result.segments[1].start_m, 300.0);
}

#[test]
fn two_sim_laps_share_a_map_and_have_a_line_distance() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let b: LapInput = input(Source::Sim, 2, constant(40.0, 60.0, 0.5));
    let result: Comparison = compare(&a, &b).unwrap();
    let map: &MapLine = result.target.map.as_ref().unwrap();
    assert_eq!(map.frame, MapFrame::LatLon);
    // both start at the same lat / lon: the origin
    assert_eq!((map.x[0], map.y[0]), (0.0, 0.0));
    let line: &Vec<f64> = result.line_distance.as_ref().unwrap();
    assert_eq!(line.len(), result.grid.len());
    assert!(line.iter().all(|d| d.abs() < 1e-6), "the same line");
}

// an F1 lap with x / y: a straight line east, 0 to `units` OpenF1 units over the lap
fn f1_with_map(lap_number: u16, units: f64) -> LapInput {
    let mut f1_lap: LapData = lap(&[0.0, 10.0, 20.0], &[0.0, 0.5, 1.0], &[]);
    f1_lap.position = vec![
        crate::read::Series {
            name: "x".into(),
            values: vec![0.0, units],
        },
        crate::read::Series {
            name: "y".into(),
            values: vec![0.0, 0.0],
        },
    ];
    f1_lap.position_time = vec![0.0, 20.0];
    input(Source::F1, lap_number, f1_lap)
}

#[test]
fn two_f1_laps_share_openf1s_frame_in_meters() {
    let result: Comparison = compare(&f1_with_map(21, 1000.0), &f1_with_map(22, 1000.0)).unwrap();
    let map: &MapLine = result.comparison.map.as_ref().unwrap();
    assert_eq!(map.frame, MapFrame::OpenF1);
    assert!(map.fit.is_none());
    // OpenF1 units to meters
    assert!(close(
        *map.x.last().unwrap(),
        1000.0 * OPENF1_UNITS_TO_M,
        1e-9
    ));
    assert!(result.line_distance.unwrap().iter().all(|d| d.abs() < 1e-9));
}

#[test]
fn an_f1_line_is_fitted_onto_a_sim_line() {
    // the transition layer: the F1 line moves into the sim lap's frame, the sim line stays
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let result: Comparison = compare(&a, &f1_with_map(21, 1000.0)).unwrap();
    let target: &MapLine = result.target.map.as_ref().unwrap();
    let comparison: &MapLine = result.comparison.map.as_ref().unwrap();
    assert_eq!(target.frame, MapFrame::LatLon);
    assert!(target.fit.is_none());
    assert_eq!(comparison.frame, MapFrame::LatLon);
    assert!(comparison.fit.is_some());
    assert!(result.line_distance.is_some());
}

#[test]
fn an_f1_target_is_fitted_onto_a_sim_comparison() {
    let b: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let result: Comparison = compare(&f1_with_map(21, 1000.0), &b).unwrap();
    assert!(result.target.map.as_ref().unwrap().fit.is_some());
    assert!(result.comparison.map.as_ref().unwrap().fit.is_none());
    assert_eq!(result.target.map.as_ref().unwrap().frame, MapFrame::LatLon);
}

#[test]
fn the_map_origin_is_the_first_sim_point() {
    // the app puts the track's edges on the map with it: a point there is (0, 0)
    let sim: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let lat0: f64 = sim
        .data
        .position
        .iter()
        .find(|s| s.name == "lat")
        .unwrap()
        .values[0];
    let lon0: f64 = sim
        .data
        .position
        .iter()
        .find(|s| s.name == "lon")
        .unwrap()
        .values[0];
    for result in [
        compare(&sim, &f1_with_map(21, 1000.0)).unwrap(),
        compare(&f1_with_map(21, 1000.0), &sim).unwrap(),
    ] {
        let [lat, lon] = result.map_origin.unwrap();
        assert!(close(lat, lat0, 1e-12) && close(lon, lon0, 1e-12));
    }
    let result: Comparison = compare(&sim, &f1_with_map(21, 1000.0)).unwrap();
    let map: &MapLine = result.target.map.as_ref().unwrap();
    assert_eq!((map.x[0], map.y[0]), (0.0, 0.0));
}

#[test]
fn two_f1_laps_have_no_map_origin() {
    let result: Comparison = compare(&f1_with_map(21, 1000.0), &f1_with_map(22, 1000.0)).unwrap();
    assert_eq!(result.map_origin, None);
}

// a lopsided loop (no symmetry for the fit to hide a slide in), as a point at each lap fraction:
// meters east / north
fn on_loop(pct: f64) -> (f64, f64) {
    let t: f64 = pct * std::f64::consts::TAU;
    (
        150.0 * t.cos() + 30.0 * (3.0 * t).cos(),
        100.0 * t.sin() + 20.0 * (2.0 * t).sin(),
    )
}

// a sim lap and an F1 lap around the loop at 50 m/s, the throttle ramping 0 -> 1 over the lap.
// the F1 lap's own fraction is `slide_m` behind where it really is (OpenF1's speed x time)
fn loop_laps(slide_m: f64) -> (LapInput, LapInput) {
    let n: usize = 2001;
    let pct: Vec<f64> = (0..n).map(|i| i as f64 / (n - 1) as f64).collect();
    let time: Vec<f64> = pct.iter().map(|p| p * LENGTH / 50.0).collect();
    let throttle: Vec<f64> = pct.clone();
    let series = |name: &str, values: Vec<f64>| crate::read::Series {
        name: name.into(),
        values,
    };
    // sim: lat / lon, ~111 km a degree north, a little less east at 50 degrees
    let mut sim: LapData = lap(&time, &pct, &[("throttle", throttle.clone())]);
    let (lat0, lon0): (f64, f64) = (50.0, 5.0);
    let east: f64 = lat0.to_radians().cos() * points::EARTH_RADIUS_M;
    let (lat, lon): (Vec<f64>, Vec<f64>) = pct
        .iter()
        .map(|p| {
            let (x, y) = on_loop(*p);
            (
                lat0 + (y / points::EARTH_RADIUS_M).to_degrees(),
                lon0 + (x / east).to_degrees(),
            )
        })
        .unzip();
    sim.position = vec![series("lat", lat), series("lon", lon)];
    // F1: x / y in OpenF1 units (decimeters), turned 40 degrees, each one slide_m further on
    let mut f1: LapData = lap(&time, &pct, &[("throttle", throttle)]);
    let (sin, cos) = 40f64.to_radians().sin_cos();
    let (x, y): (Vec<f64>, Vec<f64>) = pct
        .iter()
        .map(|p| {
            let (x, y) = on_loop(p + slide_m / LENGTH);
            (
                (cos * x - sin * y) / OPENF1_UNITS_TO_M,
                (sin * x + cos * y) / OPENF1_UNITS_TO_M,
            )
        })
        .unzip();
    f1.position = vec![series("x", x), series("y", y)];
    f1.position_time = time;
    (input(Source::Sim, 1, sim), input(Source::F1, 21, f1))
}

#[test]
fn an_f1_lap_moves_to_where_its_line_really_is() {
    let (sim, f1) = loop_laps(10.0);
    let result: Comparison = compare(&sim, &f1).unwrap();
    let (t, c) = (
        result.target.map.as_ref().unwrap(),
        result.comparison.map.as_ref().unwrap(),
    );
    assert!(c.fit.as_ref().unwrap().rms_m < 1.0);
    // the same meter is the same place now (it was 10 m apart). not the first 10 m: there the
    // F1 line is carried on straight, and this loop starts in a hairpin (Spa's line is on a
    // straight)
    for i in [20, 250, 500, 990] {
        let gap: f64 = (t.x[i] - c.x[i]).hypot(t.y[i] - c.y[i]);
        assert!(gap < 1.0, "{i}: {gap} m apart");
    }
    // and the channels went with it: what F1 said at 300 m was really at 310 m
    let throttle: &Vec<f64> = &result.comparison.channels["throttle"];
    assert!(close(throttle[310], 0.3, 0.005), "{}", throttle[310]);
    // the same speed on the same line: no time between them, start to end
    assert!(
        result.delta.iter().all(|d| d.abs() < 0.02),
        "{:?}",
        &result.delta[..20]
    );
}

#[test]
fn an_f1_target_moves_too() {
    let (sim, f1) = loop_laps(10.0);
    let result: Comparison = compare(&f1, &sim).unwrap();
    let throttle: &Vec<f64> = &result.target.channels["throttle"];
    assert!(close(throttle[310], 0.3, 0.005), "{}", throttle[310]);
}

#[test]
fn without_a_slide_nothing_moves() {
    let (sim, f1) = loop_laps(0.0);
    let result: Comparison = compare(&sim, &f1).unwrap();
    let throttle: &Vec<f64> = &result.comparison.channels["throttle"];
    assert!(close(throttle[300], 0.3, 0.005), "{}", throttle[300]);
}

#[test]
fn braking_points_and_corners_are_in_meters() {
    let n: usize = 1001;
    let time: Vec<f64> = (0..n).map(|i| i as f64 / 50.0).collect();
    let pct: Vec<f64> = (0..n).map(|i| i as f64 / 1000.0).collect();
    // slow to 20 m/s around 600 m, braking from 450 m
    let speed: Vec<f64> = (0..n)
        .map(|i| 50.0 - 30.0 * (1.0 - ((i as f64 - 600.0).abs() / 150.0).min(1.0)))
        .collect();
    let brake: Vec<f64> = (0..n)
        .map(|i| if (450..600).contains(&i) { 0.8 } else { 0.0 })
        .collect();
    let a: LapInput = input(
        Source::Sim,
        1,
        lap(&time, &pct, &[("speed", speed), ("brake", brake)]),
    );
    let b: LapInput = input(Source::Sim, 2, constant(50.0, 60.0, 0.5));
    let result: Comparison = compare(&a, &b).unwrap();
    assert_eq!(result.corners, vec![600.0]);
    assert_eq!(result.target.braking, vec![450.0]);
    assert!(result.comparison.braking.is_empty());
}

#[test]
fn a_comparison_turns_into_json_for_the_app() {
    let a: LapInput = input(Source::Sim, 1, constant(50.0, 60.0, 0.5));
    let b: LapInput = input(Source::Sim, 2, constant(40.0, 60.0, 0.5));
    let json: Value = serde_json::to_value(compare(&a, &b).unwrap()).unwrap();
    for field in [
        "track_length_m",
        "step_m",
        "grid",
        "target",
        "comparison",
        "delta",
        "full_track",
        "segments",
        "line_distance",
        "corners",
    ] {
        assert!(json.get(field).is_some(), "{field}");
    }
    assert_eq!(json["target"]["source"], "sim");
    assert_eq!(json["target"]["key"]["lap"], 1);
    assert_eq!(json["target"]["map"]["frame"], "lat_lon");
    assert!(json["target"]["channels"]["speed"].is_array());
    // a straight: no turn radius, null in JSON
    assert!(json["target"]["turn_radius"][500].is_null());
}

// ---------- real imports ----------

struct Real {
    _dir: TempDir,
    session: SessionMeta,
    entry: F1Entry,
    sim: LapInput,
    f1: LapInput,
}

// the synthetic session's lap 1 (Spa, 30 s, a straight line on the map) and Verstappen's 2023
// pole lap from the saved OpenF1 data
fn real() -> Real {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    import_file(
        &store,
        &IbtFile::parse(full_session(false, &[], 0..0)).unwrap(),
    )
    .unwrap();
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1");
    import_openf1(&store, &root, 9135, 1).unwrap();

    let session: SessionMeta = list_sessions(&store).unwrap().remove(0);
    let sim_lap: LapData = read_lap(&store, session.session_id, session.driver_id, 1).unwrap();
    let entry: F1Entry = list_f1(&store).unwrap().remove(0);
    let f1_lap: LapData = read_f1_lap(&store, 9135, 1, 21).unwrap();
    Real {
        sim: LapInput::sim(&session, sim_lap),
        f1: LapInput::f1(&entry, f1_lap),
        session,
        entry,
        _dir: dir,
    }
}

#[test]
fn lap_inputs_from_the_store_carry_their_key_length_and_segments() {
    let real: Real = real();
    assert_eq!(real.sim.key.source, Source::Sim);
    assert_eq!(real.sim.key.driver, 4242);
    assert_eq!(real.sim.key.lap, 1);
    assert!(close(real.sim.track_length_m, 6929.3, 1e-9));
    assert_eq!(
        real.sim.segments.len(),
        12,
        "Spa's segments from the track table"
    );
    assert_eq!(
        real.f1.key,
        LapKey {
            source: Source::F1,
            session: 9135,
            driver: 1,
            lap: 21
        }
    );
    assert_eq!(real.f1.track_length_m, 7004.0);
    assert_eq!(real.f1.segments, real.sim.segments, "the same track");
    assert_eq!(real.f1.label, "Max VERSTAPPEN, lap 21");
}

#[test]
fn verstappens_pole_lap_on_the_sim_track() {
    let real: Real = real();
    let result: Comparison = compare(&real.sim, &real.f1).unwrap();
    assert!(close(result.track_length_m, 6929.3, 1e-9));
    // 1:46.168 from OpenF1's lap time, give or take the line crossing
    assert!(
        close(result.comparison.lap_time, 106.168, 0.2),
        "{}",
        result.comparison.lap_time
    );
    let names: Vec<&str> = result.segments.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names[..3], ["S0", "T1", "T2-4"]);
    let sum: f64 = result.segments.iter().map(|s| s.difference).sum();
    assert!(close(sum, result.full_track.difference, 1e-9));
    // the F1 line moved onto the sim line (a straight line here, so a poor fit, but one frame)
    assert!(result.line_distance.is_some());
    let fit: &MapFit = result
        .comparison
        .map
        .as_ref()
        .unwrap()
        .fit
        .as_ref()
        .unwrap();
    // too poor to move the lap by: it stays on its own lap fraction
    assert!(fit.rms_m > MOVE_MAX_RMS_M, "{fit:?}");
    let unmoved: Aligned = align(
        &real.f1.data,
        Source::F1,
        real.sim.track_length_m,
        STEP_M,
        MIN_EVENT_S,
    )
    .unwrap();
    assert_eq!(result.comparison.time, unmoved.time);
    // OpenF1 has x / y: a map, in meters, and a turn radius in the corners
    assert!(result.comparison.map.is_some());
    let radius: Vec<f64> = result
        .comparison
        .turn_radius
        .iter()
        .flatten()
        .copied()
        .collect();
    let tightest: f64 = radius.iter().copied().fold(f64::INFINITY, f64::min);
    // La Source is a ~25 m hairpin
    assert!((10.0..60.0).contains(&tightest), "{tightest}");
}

// ---------- the golden test ----------

fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("compare")
}

// the inputs for prototype/golden.py: the two real laps as the prototype's JSON. not committed
// (prototype/data/ is git-ignored). run by scripts/golden-compare.sh
#[test]
#[ignore]
fn write_golden_inputs() {
    let real: Real = real();
    let out: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../prototype/data/golden");
    std::fs::create_dir_all(&out).unwrap();
    let sim: Value = crate::json::sim_json(&real.session, &real.sim.data);
    let f1: Value = crate::json::f1_json(&real.entry, &real.f1.data);
    std::fs::write(out.join("sim.json"), serde_json::to_string(&sim).unwrap()).unwrap();
    std::fs::write(out.join("f1.json"), serde_json::to_string(&f1).unwrap()).unwrap();
}

// every value within 1e-9 of Python's (relative for big ones: rpm, lat)
fn check(name: &str, rust: &[f64], python: &Value) {
    let python: Vec<f64> = python
        .as_array()
        .unwrap_or_else(|| panic!("{name}: not in golden.json"))
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(rust.len(), python.len(), "{name}: length");
    for (i, (r, p)) in rust.iter().zip(&python).enumerate() {
        assert!(
            (r - p).abs() <= 1e-9 * p.abs().max(1.0),
            "{name}[{i}]: rust {r} python {p}"
        );
    }
}

fn every(values: &[f64], stride: usize) -> Vec<f64> {
    values.iter().step_by(stride).copied().collect()
}

fn check_aligned(name: &str, aligned: &align::Aligned, golden: &Value) {
    let stride: usize = golden["stride"].as_u64().unwrap() as usize;
    let channel_stride: usize = golden["channel_stride"].as_u64().unwrap() as usize;
    assert_eq!(
        aligned.grid.len() as u64,
        golden[name]["grid_len"].as_u64().unwrap(),
        "{name}"
    );
    check(
        &format!("{name}.lap_time"),
        &[aligned.lap_time()],
        &Value::from(vec![golden[name]["lap_time"].clone()]),
    );
    check(
        &format!("{name}.time"),
        &every(&aligned.time, stride),
        &golden[name]["time"],
    );
    let python_channels = golden[name]["channels"].as_object().unwrap();
    assert_eq!(
        aligned.channels.len(),
        python_channels.len(),
        "{name}: channels"
    );
    for (channel, values) in python_channels {
        check(
            &format!("{name}.{channel}"),
            &every(&aligned.channels[channel], channel_stride),
            values,
        );
    }
    let python_position = golden[name]["position"].as_object().unwrap();
    assert_eq!(
        aligned.position.len(),
        python_position.len(),
        "{name}: position"
    );
    for (axis, values) in python_position {
        check(
            &format!("{name}.{axis}"),
            &every(&aligned.position[axis], channel_stride),
            values,
        );
    }
    let rows: Vec<f64> = aligned.sample_rows.iter().map(|r| *r as f64).collect();
    check(
        &format!("{name}.sample_rows"),
        &rows,
        &golden[name]["sample_rows"],
    );
    let events: Vec<f64> = aligned
        .events
        .iter()
        .flat_map(|e| [e.distance, e.seconds, e.rows as f64])
        .collect();
    check(&format!("{name}.events"), &events, &golden[name]["events"]);
}

#[test]
fn the_rust_port_matches_the_python_prototype() {
    let golden: Value = serde_json::from_str(
        &std::fs::read_to_string(golden_dir().join("golden.json"))
            .expect("run scripts/golden-compare.sh"),
    )
    .unwrap();
    let real: Real = real();
    let sim_length: f64 = real.sim.track_length_m;
    let a = align::align(&real.sim.data, Source::Sim, sim_length, STEP_M, MIN_EVENT_S).unwrap();
    let b_own = align::align(
        &real.f1.data,
        Source::F1,
        real.f1.track_length_m,
        STEP_M,
        MIN_EVENT_S,
    )
    .unwrap();
    let b = align::align(&real.f1.data, Source::F1, sim_length, STEP_M, MIN_EVENT_S).unwrap();
    check_aligned("sim", &a, &golden);
    check_aligned("f1_own", &b_own, &golden);
    check_aligned("f1_on_sim", &b, &golden);

    // Python's delta is B - A, ours target - comparison: the same numbers, flipped
    let stride: usize = golden["stride"].as_u64().unwrap() as usize;
    let flipped: Vec<f64> = points::delta(&a, &b).unwrap().iter().map(|d| -d).collect();
    check("delta", &every(&flipped, stride), &golden["delta"]);

    // app.py's corners and braking points, on the F1 lap (the synthetic one has no real corners)
    let corners: Vec<f64> = points::corners(b.channel("speed").unwrap(), STEP_M, 0.0, sim_length)
        .iter()
        .map(|i| *i as f64)
        .collect();
    check("corners", &corners, &golden["corners"]);
    let brake: &[f64] = b.channel("brake").unwrap();
    let braking: Vec<f64> = points::braking_points(brake, 0, brake.len() - 1)
        .iter()
        .map(|i| *i as f64)
        .collect();
    check("braking", &braking, &golden["braking"]);
}
