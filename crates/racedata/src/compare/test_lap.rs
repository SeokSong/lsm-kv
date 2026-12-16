// test helper (Claude): laps from plain lists, like prototype/test_align.py's lap() / constant()
// / f1(). a 1 km track unless said otherwise
use crate::import::metadata::LapMeta;
use crate::read::{LapData, Series};

use super::{LapInput, LapKey, Source};

pub(crate) const LENGTH: f64 = 1000.0;

fn series(name: &str, values: Vec<f64>) -> Series {
    Series {
        name: name.to_string(),
        values,
    }
}

fn line(from: f64, to: f64, n: usize) -> Vec<f64> {
    if n == 1 {
        return vec![from];
    }
    (0..n)
        .map(|i| from + (to - from) * i as f64 / (n - 1) as f64)
        .collect()
}

// a sim lap: lap_dist_pct, speed 50 m/s, gear 3, then `extra` (replacing a channel of the same
// name). lat / lon on a straight line north-east
pub(crate) fn lap(time: &[f64], pct: &[f64], extra: &[(&str, Vec<f64>)]) -> LapData {
    let n: usize = time.len();
    let mut channels: Vec<Series> = vec![
        series("lap_dist_pct", pct.to_vec()),
        series("speed", vec![50.0; n]),
        series("gear", vec![3.0; n]),
    ];
    for (name, values) in extra {
        channels.retain(|s| s.name != *name);
        channels.push(series(name, values.clone()));
    }
    LapData {
        lap: LapMeta {
            number: 1,
            complete: true,
            pit_lap: false,
            lap_time: None,
            key_sector_times: None,
            iracing_split_times: None,
            start_time: None,
        },
        start_time: 0.0,
        time: time.to_vec(),
        channels,
        position_time: time.to_vec(),
        position: vec![
            series("lat", line(50.0, 50.001, n)),
            series("lon", line(5.0, 5.001, n)),
            series("alt", vec![0.0; n]),
        ],
    }
}

// a whole lap at a constant speed (m/s), sampled at hz from offset_m past the line
pub(crate) fn constant(speed: f64, hz: f64, offset_m: f64) -> LapData {
    let mut distance: Vec<f64> = Vec::new();
    let mut i: usize = 0;
    loop {
        // offset + i x step, like numpy.arange
        let here: f64 = offset_m + i as f64 * (speed / hz);
        if here >= LENGTH {
            break;
        }
        distance.push(here);
        i += 1;
    }
    let time: Vec<f64> = distance.iter().map(|d| d / speed).collect();
    let pct: Vec<f64> = distance.iter().map(|d| d / LENGTH).collect();
    lap(&time, &pct, &[])
}

// an F1 lap: x / y / z at their own moments. none here: 3 zero rows without times, like the
// Python test (an F1 lap with fewer than 2 position times has no map)
pub(crate) fn f1(time: &[f64], pct: &[f64], extra: &[(&str, Vec<f64>)]) -> LapData {
    let mut data: LapData = lap(time, pct, extra);
    data.position = vec![
        series("x", vec![0.0; 3]),
        series("y", vec![0.0; 3]),
        series("z", vec![0.0; 3]),
    ];
    data.position_time = Vec::new();
    data
}

// a LapInput around a lap, on the 1 km track. lap: the key's lap number
pub(crate) fn input(source: Source, lap_number: u16, data: LapData) -> LapInput {
    LapInput {
        key: LapKey {
            source,
            session: 7,
            driver: 1,
            lap: lap_number,
        },
        label: format!("test, lap {lap_number}"),
        source,
        track_length_m: LENGTH,
        key_sector_lines: vec![0.3, 0.7],
        segments: Vec::new(),
        data,
    }
}
