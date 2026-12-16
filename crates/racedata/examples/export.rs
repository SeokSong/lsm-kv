//! lists the laps in a store (sim sessions and F1 drivers), or writes one lap as JSON for the
//! python prototype. the file layout is racedata::json's: the same header for both sources.
//!
//! run with:
//!   cargo run -p racedata --example export -- <store dir>
//!       lists sim sessions and F1 drivers with their complete laps
//!   cargo run -p racedata --example export -- <store dir> sim <session id> <lap>
//!       writes prototype/data/sim-<session>-lap<n>.json
//!   cargo run -p racedata --example export -- <store dir> f1 <session key> <driver number> <lap>
//!       writes prototype/data/f1-<session>-<driver>-lap<n>.json
//!
//! prototype/data/ is git ignored: the files hold your name and session data

use std::path::{Path, PathBuf};

use lsm_kv::config::Config;
use lsm_kv::manifest::MANIFEST_FILE_NAME;
use lsm_kv::store::Store;
use racedata::import::metadata::{LapMeta, SessionMeta};
use racedata::json::{f1_file_name, f1_json, sim_file_name, sim_json};
use racedata::read::{F1Entry, LapData, list_f1, list_sessions, read_f1_lap, read_lap};
use serde_json::Value;

const USAGE: &str =
    "usage: export <store dir> [sim <session id> <lap> | f1 <session key> <driver number> <lap>]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }

    let store: Store = open_existing(Path::new(&args[0]));

    // the count and the second word together pick what to do
    match (args.len(), args.get(1).map(String::as_str)) {
        (1, None) => list(&store),
        (4, Some("sim")) => export_sim(&store, &args[2], &args[3]),
        (5, Some("f1")) => export_f1(&store, &args[2], &args[3], &args[4]),
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }
}

// the store must already exist: Store::open would make a new, empty one at a mistyped path (and
// this tool would then find nothing). a store folder always has a MANIFEST
fn open_existing(dir: &Path) -> Store {
    if !dir.join(MANIFEST_FILE_NAME).is_file() {
        eprintln!(
            "no store at {}: check the path (relative paths start at the repo root)",
            dir.display()
        );
        std::process::exit(1);
    }
    Store::open(dir, Config::default()).expect("open the store")
}

// sim:
// session 1794869519: Circuit de Spa-Francorchamps, Mercedes-AMG W13 E Performance
//   lap 1: 165.172 s
// F1:
// session 9135 (Qualifying), driver 1: Max VERSTAPPEN, Red Bull Racing
//   lap 21: 106.168 s
fn list(store: &Store) {
    println!("sim:");
    for session in list_sessions(store).expect("list sim sessions") {
        println!(
            "session {}: {}, {}",
            session.session_id, session.track_display_name, session.car
        );
        print_laps(&session.laps);
    }

    println!("F1:");
    for entry in list_f1(store).expect("list F1 drivers") {
        println!(
            "session {} ({}), driver {}: {}, {}",
            entry.session.session_key,
            entry.session.session_name,
            entry.driver.driver_number,
            entry.driver.full_name,
            entry.driver.team_name.as_deref().unwrap_or("no team"),
        );
        print_laps(&entry.driver.laps);
    }
}

// complete laps only: an incomplete lap has no time
fn print_laps(laps: &[LapMeta]) {
    for lap in laps.iter().filter(|lap| lap.complete) {
        println!("  lap {}: {:.3} s", lap.number, lap.lap_time.unwrap());
    }
}

fn export_sim(store: &Store, session_arg: &str, lap_arg: &str) {
    let session_id: u32 = session_arg.parse().expect("session id is a number");
    let lap: u16 = lap_arg.parse().expect("lap is a number");

    let sessions: Vec<SessionMeta> = list_sessions(store).expect("list sim sessions");
    let session: &SessionMeta = sessions
        .iter()
        .find(|session| session.session_id == session_id)
        .expect("no sim session with that id");
    let data: LapData = read_lap(store, session_id, session.driver_id, lap).expect("read the lap");
    write(
        &sim_file_name(session_id, lap),
        &sim_json(session, &data),
        &data,
    );
}

fn export_f1(store: &Store, session_arg: &str, driver_arg: &str, lap_arg: &str) {
    let session_key: u32 = session_arg.parse().expect("session key is a number");
    let driver: u16 = driver_arg.parse().expect("driver number is a number");
    let lap: u16 = lap_arg.parse().expect("lap is a number");

    let entries: Vec<F1Entry> = list_f1(store).expect("list F1 drivers");
    let entry: &F1Entry = entries
        .iter()
        .find(|entry| {
            entry.session.session_key == session_key && entry.driver.driver_number == driver
        })
        .expect("no F1 driver with that session and number");
    let data: LapData = read_f1_lap(store, session_key, driver, lap).expect("read the lap");
    write(
        &f1_file_name(session_key, driver, lap),
        &f1_json(entry, &data),
        &data,
    );
}

// prototype/data/<name>, made if missing
fn write(name: &str, file: &Value, data: &LapData) {
    let dir: &str = "prototype/data";
    std::fs::create_dir_all(dir).expect("create prototype/data");
    let path: PathBuf = PathBuf::from(dir).join(name);
    std::fs::write(&path, file.to_string()).expect("write the lap file");
    println!(
        "wrote {} ({} rows, {} position rows)",
        path.display(),
        data.time.len(),
        data.position_time.len()
    );
}
