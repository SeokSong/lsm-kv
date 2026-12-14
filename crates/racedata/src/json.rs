// one lap as a JSON file for the prototype (and later the app): the same header for a sim lap and
// an F1 lap, then the arrays (md-notes/f1-compare-decisions.md step 3)
//
// { "format": 1, "source": "iracing" | "openf1", "label": "Max VERSTAPPEN, lap 21",
//   "track_name": ..., "track_length_m": ..., "key_sector_lines": [...], "lap": { LapMeta },
//   "start_time": ..., "time": [...], "channels": { "speed": [...], ... },
//   "position_time": [...], "position": { "x": [...], ... }, "meta": { the stored metadata } }
use serde_json::{Map, Value, json};

use crate::import::metadata::SessionMeta;
use crate::read::{F1Entry, LapData, Series};

// bump when the file's layout changes
pub const FORMAT: u32 = 1;

// what both sources write at the top of a lap file
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    pub source: String,
    pub label: String,
    pub track_name: String,
    pub track_length_m: f64,
    pub key_sector_lines: Vec<f64>,
}

impl Header {
    pub fn sim(session: &SessionMeta, lap: u16) -> Header {
        let source: String = String::from("iracing");
        let label = format!("{name}, lap {lap}", name = session.driver_name);
        let track_name = session.track_display_name.clone();
        let track_length_m = session.track_length_m;
        let key_sector_lines = session.key_sector_lines.to_vec();
        Header {
            source,
            label,
            track_name,
            track_length_m,
            key_sector_lines,
        }
    }

    pub fn f1(entry: &F1Entry, lap: u16) -> Header {
        let source = String::from("openf1");
        let label = format!("{driver}, lap {lap}", driver = entry.driver.full_name);
        let track_name = entry.session.track_name.clone();
        let track_length_m = entry.session.lap_length_m;
        let key_sector_lines = entry.session.key_sector_lines.clone();
        Header {
            source,
            label,
            track_name,
            track_length_m,
            key_sector_lines,
        }
    }
}

pub fn lap_json(header: &Header, meta: Value, data: &LapData) -> Value {
    json!({
            "format": FORMAT,
            "source": header.source,
            "label": header.label,
            "track_name": header.track_name,
            "track_length_m": header.track_length_m,
            "key_sector_lines": header.key_sector_lines,
            "lap": data.lap,
            "start_time": data.start_time,
            "time": data.time,
            "channels": by_name(&data.channels),
            "position_time": data.position_time,
            "position": by_name(&data.position),
            "meta": meta,
    })
}

pub fn sim_json(session: &SessionMeta, data: &LapData) -> Value {
    let header = Header::sim(session, data.lap.number);
    let meta = json!(session);
    lap_json(&header, meta, data)
}

pub fn f1_json(entry: &F1Entry, data: &LapData) -> Value {
    let header = Header::f1(entry, data.lap.number);
    let meta = json!({"session": entry.session, "driver": entry.driver});
    lap_json(&header, meta, data)
}

pub fn sim_file_name(session: u32, lap: u16) -> String {
    format!("sim-{session}-lap{lap}.json")
}

pub fn f1_file_name(session: u32, driver: u16, lap: u16) -> String {
    format!("f1-{session}-{driver}-lap{lap}.json")
}

// [Series { name: "speed", values }, ...] -> { "speed": [...], ... }   (moved from export.rs)
fn by_name(list: &[Series]) -> Map<String, Value> {
    let mut map: Map<String, Value> = Map::new();
    for series in list {
        map.insert(series.name.clone(), json!(series.values));
    }
    map
}

#[cfg(test)]
mod tests;
