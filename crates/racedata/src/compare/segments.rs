// the lap in segments, VRS's top bar: "FULL TRACK 0.422s | S0 0.000s | T1-2 -0.008s | ...".
// T = a group of corners, a straight is named after where it is. each segment's time on both
// laps and the difference (target - comparison: above 0 the target lost time there).
// the segments come from the track table (tracks/tracks.toml), or the key sectors (S1, S2, S3)
// on a track that has none
use serde::Serialize;

use crate::track::SegmentLine;

use super::align::Aligned;
use super::grid::interp;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentTime {
    pub name: String,
    // where it starts and ends on the grid, m
    pub start_m: f64,
    pub end_m: f64,
    // s spent in it
    pub target: f64,
    pub comparison: f64,
    // target - comparison: above 0 the target was slower here
    pub difference: f64,
}

// the track's segments, or the key sectors as S1, S2, ... when it has none
pub fn segment_lines(track_segments: &[SegmentLine], key_sector_lines: &[f64]) -> Vec<SegmentLine> {
    if !track_segments.is_empty() {
        return track_segments.to_vec();
    }
    std::iter::once(0.0)
        .chain(key_sector_lines.iter().copied())
        .enumerate()
        .map(|(i, start)| SegmentLine {
            name: format!("S{}", i + 1),
            start,
        })
        .collect()
}

// each segment from its start to the next one's, the last to the track length
pub fn segment_times(
    lines: &[SegmentLine],
    length: f64,
    target: &Aligned,
    comparison: &Aligned,
) -> Vec<SegmentTime> {
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let end: f64 = lines.get(i + 1).map_or(1.0, |next| next.start);
            between(
                &line.name,
                line.start * length,
                end * length,
                target,
                comparison,
            )
        })
        .collect()
}

// the whole lap, 0 m to the track length
pub fn full_track(length: f64, target: &Aligned, comparison: &Aligned) -> SegmentTime {
    between("Full track", 0.0, length, target, comparison)
}

fn between(
    name: &str,
    start_m: f64,
    end_m: f64,
    target: &Aligned,
    comparison: &Aligned,
) -> SegmentTime {
    let spent = |lap: &Aligned| -> f64 {
        let at: Vec<f64> = interp(&[start_m, end_m], &lap.grid, &lap.time);
        at[1] - at[0]
    };
    let target_s: f64 = spent(target);
    let comparison_s: f64 = spent(comparison);
    SegmentTime {
        name: name.to_string(),
        start_m,
        end_m,
        target: target_s,
        comparison: comparison_s,
        difference: target_s - comparison_s,
    }
}

#[cfg(test)]
mod tests;
