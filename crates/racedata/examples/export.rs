//! lists the sessions in a store, or writes one lap as JSON for the python prototype.
//!
//! run with:
//!   cargo run -p racedata --example export -- <store dir>                     lists sessions and complete laps
//!   cargo run -p racedata --example export -- <store dir> <session id> <lap>  writes prototype/data/<session>-lap<n>.json
//!
//! prototype/data/ is git ignored: the files hold your name and session data

use std::path::{Path, PathBuf};

use lsm_kv::config::Config;
use lsm_kv::store::Store;
use racedata::import::metadata::SessionMeta;
use racedata::read::{LapData, Series, list_sessions, read_lap};
use serde_json::{Map, Value, json};

const USAGE: &str = "usage: export <store dir> [<session id> <lap>]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }

    let store: Store = Store::open(Path::new(&args[0]), Config::default()).expect("Open the store");

    let sessions: Vec<SessionMeta> = list_sessions(&store).expect("list sessions");
    match args.len() {
        1 => {
            for session in &sessions {
                print_session(session);
            }
        }
        3 => export_lap(&store, &sessions, &args[1], &args[2]),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

// session 1794869519: Circuit de Spa-Francorchamps, Mercedes-AMG W13 E Performance
//   lap 1: 165.172 s
//   lap 2: 124.773 s
fn print_session(session: &SessionMeta) {
    println!(
        "session {}: {}, {}",
        session.session_id, session.track_display_name, session.car
    );

    for lap in session.laps.iter().filter(|lap| lap.complete) {
        println!(" lap {}: {:.3} s", lap.number, lap.lap_time.unwrap());
    }
}

fn export_lap(store: &Store, sessions: &[SessionMeta], session_arg: &str, lap_arg: &str) {
    let session_id: u32 = session_arg.parse().expect("session id is a number");
    let lap: u16 = lap_arg.parse().expect("lap is a number");

    let session: &SessionMeta = sessions
        .iter()
        .find(|session| session.session_id == session_id)
        .expect("no session with that id");
    let data: LapData = read_lap(store, session_id, session.driver_id, lap).expect("read the lap");
    let path: PathBuf = PathBuf::from("prototype/data").join(format!("{session_id}-lap{lap}.json"));
    std::fs::create_dir_all("prototype/data").expect("create prototype/data");
    std::fs::write(&path, to_json(session, &data).to_string()).expect("write the lap file");
    println!("wrote {} ({} rows)", path.display(), data.time.len());
}

// the whole file: { "session": ..., "lap": ..., "start_time": ..., "time": [...],
//                   "channels": { "speed": [...], ... }, "position": { "lat": [...], ... } }
fn to_json(session: &SessionMeta, data: &LapData) -> Value {
    // json! builds JSON from Rust values. anything with Serialize goes in as is: SessionMeta and
    // LapMeta (their derive), Vec<f64>, numbers. by_name turns a Vec<Series> into { name: values }
    json!({
        "session": session,
        "lap": data.lap,
        "start_time": data.start_time,
        "time": data.time,
        "channels": by_name(&data.channels),
        "position": by_name(&data.position),
    })
}

// [Series { name: "speed", values }, ...] -> { "speed": [...], ... }
fn by_name(list: &[Series]) -> Map<String, Value> {
    let mut map: Map<String, Value> = Map::new();
    for series in list {
        map.insert(series.name.clone(), json!(series.values));
    }
    map
}
