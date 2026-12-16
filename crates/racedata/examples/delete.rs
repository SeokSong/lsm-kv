//! deletes a session from a store, after asking. sim: one driver's session. F1: the whole
//! session, every driver imported from it (md-notes/delete-session-decisions.md)
//!
//! run with:
//!   cargo run -p racedata --example delete -- <store dir>
//!       lists what can be deleted
//!   cargo run -p racedata --example delete -- <store dir> sim <session id> <driver id>
//!   cargo run -p racedata --example delete -- <store dir> f1 <session key>
//!
//! asks to type yes before deleting. in Docker, pipe the answer in: echo yes | docker compose run --rm -T dev ...

use std::io::BufRead;
use std::path::Path;

use lsm_kv::config::Config;
use lsm_kv::manifest::MANIFEST_FILE_NAME;
use lsm_kv::store::{DropInfo, Store};
use racedata::delete::{delete_f1_session, delete_sim_session};
use racedata::import::metadata::SessionMeta;
use racedata::read::{F1Entry, list_f1, list_sessions};

const USAGE: &str = "usage: delete <store dir> [sim <session id> <driver id> | f1 <session key>]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }

    let store: Store = open_existing(Path::new(&args[0]));

    match (args.len(), args.get(1).map(String::as_str)) {
        (1, None) => list(&store),
        (4, Some("sim")) => delete_sim(&store, &args[2], &args[3]),
        (3, Some("f1")) => delete_f1(&store, &args[2]),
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
//   sim 1794869519 123456: Circuit de Spa-Francorchamps, Mercedes-AMG W13 E Performance, 3 laps
// F1 (a session goes whole, with every driver):
//   f1 9135: Qualifying, Spa-Francorchamps 2023: VER, LEC
fn list(store: &Store) {
    println!("sim:");
    for session in list_sessions(store).expect("list sim sessions") {
        println!(
            "  sim {} {}: {}, {}, {} laps",
            session.session_id,
            session.driver_id,
            session.track_display_name,
            session.car,
            session.laps.len()
        );
    }

    println!("F1 (a session goes whole, with every driver):");
    let entries: Vec<F1Entry> = list_f1(store).expect("list F1 drivers");
    let mut sessions: Vec<u32> = entries.iter().map(|e| e.session.session_key).collect();
    sessions.dedup(); // list_f1 is in key order: a session's drivers are next to each other
    for session in sessions {
        let drivers: Vec<&F1Entry> = drivers_of(&entries, session);
        let first: &F1Entry = drivers[0];
        println!(
            "  f1 {}: {}, {} {}: {}",
            session,
            first.session.session_name,
            first.session.circuit_short_name,
            first.session.year,
            acronyms(&drivers)
        );
    }
}

fn delete_sim(store: &Store, session_arg: &str, driver_arg: &str) {
    let session_id: u32 = session_arg.parse().expect("session id is a number");
    let driver_id: u32 = driver_arg.parse().expect("driver id is a number");

    let sessions: Vec<SessionMeta> = list_sessions(store).expect("list sim sessions");
    let Some(session) = sessions
        .iter()
        .find(|s| s.session_id == session_id && s.driver_id == driver_id)
    else {
        eprintln!("no sim session {session_id} of driver {driver_id}");
        std::process::exit(1);
    };

    println!(
        "this deletes sim session {session_id}: {}, {}, {} laps",
        session.track_display_name,
        session.car,
        session.laps.len()
    );
    if !confirmed() {
        println!("nothing deleted");
        return;
    }
    let info: DropInfo = delete_sim_session(store, session_id, driver_id).expect("delete");
    print_deleted(&info);
}

fn delete_f1(store: &Store, session_arg: &str) {
    let session_key: u32 = session_arg.parse().expect("session key is a number");

    let entries: Vec<F1Entry> = list_f1(store).expect("list F1 drivers");
    let drivers: Vec<&F1Entry> = drivers_of(&entries, session_key);
    if drivers.is_empty() {
        eprintln!("no F1 session {session_key}");
        std::process::exit(1);
    }

    let first: &F1Entry = drivers[0];
    println!(
        "this deletes F1 session {session_key} ({}, {} {}) for EVERY driver, not just one:",
        first.session.session_name, first.session.circuit_short_name, first.session.year
    );
    for entry in &drivers {
        println!(
            "  {} {} ({} laps)",
            entry.driver.driver_number,
            entry.driver.full_name,
            entry.driver.laps.len()
        );
    }
    if !confirmed() {
        println!("nothing deleted");
        return;
    }
    let info: DropInfo = delete_f1_session(store, session_key).expect("delete");
    print_deleted(&info);
}

// every driver of one F1 session
fn drivers_of(entries: &[F1Entry], session: u32) -> Vec<&F1Entry> {
    entries
        .iter()
        .filter(|entry| entry.session.session_key == session)
        .collect()
}

// "VER, LEC"
fn acronyms(drivers: &[&F1Entry]) -> String {
    drivers
        .iter()
        .map(|entry| entry.driver.name_acronym.as_str())
        .collect::<Vec<&str>>()
        .join(", ")
}

// true only when the answer is "yes", in any case (Yes, YES). anything else keeps the data
fn confirmed() -> bool {
    println!("type yes to delete:");
    let mut answer: String = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .expect("read the answer");
    answer.trim().eq_ignore_ascii_case("yes")
}

fn print_deleted(info: &DropInfo) {
    let freed: String = if info.bytes >= 1_000_000 {
        format!("{:.1} MB", info.bytes as f64 / 1_000_000.0)
    } else {
        format!("{} KB", info.bytes / 1000)
    };
    println!("deleted: {} files, {freed} freed", info.files);
}
