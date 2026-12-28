// two laps compared on one distance grid: what the app's comparison screen shows (VRS layout,
// md/COMPARE.md). the Rust port of prototype/align.py and the math in prototype/app.py, plus
// VRS's segments, line distance and turn radius. numbers only: the wording is the UI's
//
//   let target = LapInput::sim(&session, read_lap(&store, session_id, driver_id, 2)?);
//   let comparison = LapInput::f1(&entry, read_f1_lap(&store, 9135, 1, 21)?);
//   let comparison: Comparison = compare(&target, &comparison)?;   // serde::Serialize
//
// both laps go on the target's track length: the same lap fraction is the same point. sim vs F1:
// then the F1 lap is moved to where its line really is on the sim's (fit.rs, Aligned::moved)
pub mod align;
pub mod fit;
pub mod grid;
pub mod line;
pub mod points;
pub mod segments;
#[cfg(test)]
pub(crate) mod test_lap;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::import::metadata::SessionMeta;
use crate::json::Header;
use crate::read::{F1Entry, LapData};
use crate::track::{self, SegmentLine};

use align::{Aligned, align};
pub use fit::MapFit;
use fit::{Fitted, fit_onto};
pub use grid::{Event, MIN_EVENT_S, STEP_M};
use line::{line_distance, turn_radius};
use points::{braking_points, corners, delta, to_xy};
use segments::{SegmentTime, full_track, segment_lines, segment_times};

// the F1 lap is moved by its line (Aligned::moved) only when the lines fit this well, rms m.
// Spa: 1.9 m. a poor fit (another track, a made-up lap) would move it to the wrong places
pub const MOVE_MAX_RMS_M: f64 = 5.0;

// OpenF1's x / y are about decimeters: Verstappen's Spa lap measures ~69,400 units for 7004 m
pub const OPENF1_UNITS_TO_M: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    // iRacing, from an .ibt file
    Sim,
    // OpenF1
    F1,
}

// which lap this is. the comparison refuses only one pair: a lap against itself
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LapKey {
    pub source: Source,
    pub session: u32,
    pub driver: u32,
    pub lap: u16,
}

#[derive(Debug)]
pub enum CompareError {
    // the same lap twice
    SameLap,
    // fewer than 2 rows that move forward: nothing to draw a line through
    TooFewRows,
    // a delta between laps on different grids (a bug: compare puts both on the target's)
    DifferentGrids,
    // the lap has no such channel (every import writes lap_dist_pct)
    MissingChannel(&'static str),
}

// one lap ready to compare: the arrays and what's needed around them
#[derive(Debug, Clone, PartialEq)]
pub struct LapInput {
    pub key: LapKey,
    // "<driver>, lap 2"
    pub label: String,
    pub source: Source,
    // sim: iRacing's length. F1: the track table's
    pub track_length_m: f64,
    // lap fractions where sector 2, 3, ... start
    pub key_sector_lines: Vec<f64>,
    // the track table's segments, empty when it has none
    pub segments: Vec<SegmentLine>,
    pub data: LapData,
}

impl LapInput {
    pub fn sim(session: &SessionMeta, data: LapData) -> LapInput {
        let header: Header = Header::sim(session, data.lap.number);
        LapInput {
            key: LapKey {
                source: Source::Sim,
                session: session.session_id,
                driver: session.driver_id,
                lap: data.lap.number,
            },
            label: header.label,
            source: Source::Sim,
            track_length_m: header.track_length_m,
            key_sector_lines: header.key_sector_lines,
            segments: track::by_iracing_id(session.track_id)
                .map(|track| track.segments)
                .unwrap_or_default(),
            data,
        }
    }

    pub fn f1(entry: &F1Entry, data: LapData) -> LapInput {
        let header: Header = Header::f1(entry, data.lap.number);
        LapInput {
            key: LapKey {
                source: Source::F1,
                session: entry.session.session_key,
                driver: u32::from(entry.driver.driver_number),
                lap: data.lap.number,
            },
            label: header.label,
            source: Source::F1,
            track_length_m: header.track_length_m,
            key_sector_lines: header.key_sector_lines,
            segments: track::by_openf1_circuit(entry.session.circuit_key)
                .map(|track| track.segments)
                .unwrap_or_default(),
            data,
        }
    }
}

// which coordinates a map line is in. two lines can only be compared in the same frame
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MapFrame {
    // sim: meters east / north of the first sim lap's start. an F1 line compared with a sim lap
    // is moved into this frame too (fit.rs), its MapLine says so
    LatLon,
    // F1: OpenF1's x / y, in meters
    OpenF1,
}

// the lap's line on the map, a point per grid point, m
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MapLine {
    pub frame: MapFrame,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    // Some: this line was moved onto the other lap's (an F1 line onto a sim line): approximate,
    // the UI can say so
    pub fit: Option<MapFit>,
}

// one lap of a comparison: everything at each grid point
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComparedLap {
    pub key: LapKey,
    pub label: String,
    pub source: Source,
    // s, 0 m to the track length
    pub lap_time: f64,
    // s since the lap passed 0 m
    pub time: Vec<f64>,
    // every channel by name (md/CHUNK.md names, stored units: speed m/s, pedals 0..1)
    pub channels: BTreeMap<String, Vec<f64>>,
    // None: no position (an F1 lap without x / y)
    pub map: Option<MapLine>,
    // m, None on straights and without a map
    pub turn_radius: Vec<Option<f64>>,
    // stops, spins, going backwards
    pub events: Vec<Event>,
    // where the real samples are, m (F1 charts draw dots there)
    pub sample_distance: Vec<f64>,
    // where the brake goes past BRAKE_ON, m
    pub braking: Vec<f64>,
}

// what the comparison screen draws
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    // the target's, both laps are on it
    pub track_length_m: f64,
    pub step_m: f64,
    // m: 0, step, ..., track length
    pub grid: Vec<f64>,
    pub target: ComparedLap,
    pub comparison: ComparedLap,
    // target - comparison, s: above 0 the target is behind
    pub delta: Vec<f64>,
    // the top bar: the whole lap, then each segment
    pub full_track: SegmentTime,
    pub segments: Vec<SegmentTime>,
    // the comparison's line left (> 0) or right (< 0) of the target's, m. sim vs F1: after the
    // F1 line is fitted onto the sim line (approximate, see the map's fit). None without maps
    pub line_distance: Option<Vec<f64>>,
    // the target's corners: the slowest point of each, m
    pub corners: Vec<f64>,
    // [lat, lon] the map's meters count from (to_xy): the first point of the first sim lap.
    // None: no sim lap, the map is in OpenF1's frame. the app puts the track's edges on it
    pub map_origin: Option<[f64; 2]>,
}

pub fn compare(target: &LapInput, comparison: &LapInput) -> Result<Comparison, CompareError> {
    if target.key == comparison.key {
        return Err(CompareError::SameLap);
    }
    let length: f64 = target.track_length_m;
    let aligned_target: Aligned = align(&target.data, target.source, length, STEP_M, MIN_EVENT_S)?;
    let aligned_comparison: Aligned = align(
        &comparison.data,
        comparison.source,
        length,
        STEP_M,
        MIN_EVENT_S,
    )?;

    // every sim line counts from one point, so two sim laps share the frame
    let origin: Option<(f64, f64)> =
        [&aligned_target, &aligned_comparison]
            .iter()
            .find_map(|aligned| {
                Some((
                    aligned.position.get("lat")?[0],
                    aligned.position.get("lon")?[0],
                ))
            });
    let (target_map, comparison_map, moved) = one_frame(
        map_line(&aligned_target, origin),
        map_line(&aligned_comparison, origin),
    );
    // the fitted lap goes where its line really is on the other's
    let (aligned_target, aligned_comparison) = match &moved {
        Moved::Target(along) => (
            aligned_target.moved(along, target.source),
            aligned_comparison,
        ),
        Moved::Comparison(along) => (
            aligned_target,
            aligned_comparison.moved(along, comparison.source),
        ),
        Moved::Neither => (aligned_target, aligned_comparison),
    };
    let target_map: Option<MapLine> = target_map.map(|line| match &moved {
        Moved::Target(along) => line.moved(along, &aligned_target.grid),
        _ => line,
    });
    let comparison_map: Option<MapLine> = comparison_map.map(|line| match &moved {
        Moved::Comparison(along) => line.moved(along, &aligned_comparison.grid),
        _ => line,
    });

    let delta: Vec<f64> = delta(&aligned_target, &aligned_comparison)?;
    let lines: Vec<SegmentLine> = segment_lines(&target.segments, &target.key_sector_lines);
    let segments: Vec<SegmentTime> =
        segment_times(&lines, length, &aligned_target, &aligned_comparison);
    let full_track: SegmentTime = full_track(length, &aligned_target, &aligned_comparison);

    let line_distance: Option<Vec<f64>> = match (&target_map, &comparison_map) {
        (Some(t), Some(c)) if t.frame == c.frame => Some(line_distance(&t.x, &t.y, &c.x, &c.y)),
        _ => None,
    };

    let corners: Vec<f64> = aligned_target
        .channel("speed")
        .map(|speed| corners(speed, STEP_M, 0.0, length))
        .unwrap_or_default()
        .iter()
        .map(|i| aligned_target.grid[*i])
        .collect();

    Ok(Comparison {
        track_length_m: length,
        step_m: STEP_M,
        delta,
        full_track,
        segments,
        line_distance,
        corners,
        map_origin: origin.map(|(lat, lon)| [lat, lon]),
        target: compared_lap(target, aligned_target, target_map),
        comparison: compared_lap(comparison, aligned_comparison, comparison_map),
        grid: grid::grid_for(length, STEP_M),
    })
}

// sim: lat / lon to meters from the origin. F1: x / y to meters
fn map_line(aligned: &Aligned, origin: Option<(f64, f64)>) -> Option<MapLine> {
    if let (Some(lat), Some(lon), Some((lat0, lon0))) = (
        aligned.position.get("lat"),
        aligned.position.get("lon"),
        origin,
    ) {
        let (x, y) = to_xy(lat, lon, lat0, lon0);
        return Some(MapLine {
            frame: MapFrame::LatLon,
            x,
            y,
            fit: None,
        });
    }
    let meters =
        |values: &Vec<f64>| -> Vec<f64> { values.iter().map(|v| v * OPENF1_UNITS_TO_M).collect() };
    Some(MapLine {
        frame: MapFrame::OpenF1,
        x: meters(aligned.position.get("x")?),
        y: meters(aligned.position.get("y")?),
        fit: None,
    })
}

// which lap's line was fitted onto the other's, and where each of its points really is on the
// other's line, m (Fitted::along)
enum Moved {
    Neither,
    Target(Vec<f64>),
    Comparison(Vec<f64>),
}

// sim vs F1: the F1 line is moved onto the sim line (fit.rs), so both are in the sim's frame.
// every other pair is left as it is
fn one_frame(
    target: Option<MapLine>,
    comparison: Option<MapLine>,
) -> (Option<MapLine>, Option<MapLine>, Moved) {
    // the fitted line, and its along when the fit is good enough to move the lap by
    let onto = |fixed: &MapLine, moving: MapLine| -> (MapLine, Option<Vec<f64>>) {
        match fit_onto(&fixed.x, &fixed.y, &moving.x, &moving.y, STEP_M) {
            Some(Fitted { x, y, fit, along }) => {
                let along: Option<Vec<f64>> =
                    (fit.rms_m <= MOVE_MAX_RMS_M).then(|| align::smoothed_along(&along, STEP_M));
                let line: MapLine = MapLine {
                    frame: fixed.frame,
                    x,
                    y,
                    fit: Some(fit),
                };
                (line, along)
            }
            None => (moving, None),
        }
    };
    match (target, comparison) {
        (Some(t), Some(c)) if t.frame == MapFrame::LatLon && c.frame == MapFrame::OpenF1 => {
            let (c, along) = onto(&t, c);
            let moved: Moved = along.map_or(Moved::Neither, Moved::Comparison);
            (Some(t), Some(c), moved)
        }
        (Some(t), Some(c)) if t.frame == MapFrame::OpenF1 && c.frame == MapFrame::LatLon => {
            let (t, along) = onto(&c, t);
            let moved: Moved = along.map_or(Moved::Neither, Moved::Target);
            (Some(t), Some(c), moved)
        }
        (t, c) => (t, c, Moved::Neither),
    }
}

impl MapLine {
    // the line put back on the grid like its lap (Aligned::moved), carried on straight past its
    // ends
    fn moved(self, along: &[f64], grid: &[f64]) -> MapLine {
        let (keep, _) = grid::forward_only(along, along, f64::INFINITY);
        let at: Vec<f64> = keep.iter().map(|i| along[*i]).collect();
        if at.len() < 2 {
            return self;
        }
        let on_grid = |values: &[f64]| -> Vec<f64> {
            let values: Vec<f64> = keep.iter().map(|i| values[*i]).collect();
            align::extended(grid, &at, &values)
        };
        MapLine {
            x: on_grid(&self.x),
            y: on_grid(&self.y),
            ..self
        }
    }
}

fn compared_lap(input: &LapInput, aligned: Aligned, map: Option<MapLine>) -> ComparedLap {
    let turn_radius: Vec<Option<f64>> = match &map {
        Some(line) => turn_radius(&line.x, &line.y, STEP_M, &aligned.sample_distance),
        None => vec![None; aligned.grid.len()],
    };
    let braking: Vec<f64> = aligned
        .channel("brake")
        .map(|brake| braking_points(brake, 0, brake.len().saturating_sub(1)))
        .unwrap_or_default()
        .iter()
        .map(|i| aligned.grid[*i])
        .collect();
    ComparedLap {
        key: input.key.clone(),
        label: input.label.clone(),
        source: input.source,
        lap_time: aligned.lap_time(),
        map,
        turn_radius,
        braking,
        time: aligned.time,
        channels: aligned.channels,
        events: aligned.events,
        sample_distance: aligned.sample_distance,
    }
}

#[cfg(test)]
mod tests;
