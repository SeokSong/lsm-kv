//! OpenF1 from the command line: find a session and a driver, then fetch and import them.
//!
//! run with (in Docker, from the repo root):
//!   cargo run -p racedata --example openf1 -- meetings 2023                       the year's race weekends
//!   cargo run -p racedata --example openf1 -- sessions 1216                       a weekend's sessions
//!   cargo run -p racedata --example openf1 -- drivers 9135                        who drove in a session
//!   cargo run -p racedata --example openf1 -- import <store dir> 9135 1 [lines|official]
//!
//! downloads are cached in crates/racedata/data/openf1/ (git ignored). to compare the two sector
//! cuts, import the same driver into two store folders, one per cut

use std::path::{Path, PathBuf};

use lsm_kv::config::Config;
use lsm_kv::store::Store;
use racedata::keys::f1_driver_key;
use racedata::openf1::fetch::{self, http_get};
use racedata::openf1::import::{F1ImportError, import_openf1};
use racedata::openf1::laps::SectorCut;
use racedata::openf1::metadata::F1DriverMeta;

const USAGE: &str = "usage: openf1 meetings <year> | sessions <meeting> | drivers <session> | import <store dir> <session> <driver> [lines|official]";
const CACHE: &str = "crates/racedata/data/openf1";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the i-th argument as text, or None. number(i): as a number, or the usage and exit
    let arg = |i: usize| args.get(i).map(String::as_str);
    let number = |i: usize| -> u32 {
        arg(i)
            .and_then(|text| text.parse().ok())
            .unwrap_or_else(|| usage())
    };

    match arg(0) {
        Some("meetings") => {
            for meeting in fetch::meetings(number(1) as i32, &mut http_get).expect("meetings") {
                println!(
                    "{:>5}  {}  {} ({})",
                    meeting.meeting_key,
                    &meeting.date_start[..10],
                    meeting.meeting_name,
                    meeting.circuit_short_name
                );
            }
        }
        Some("sessions") => {
            for session in fetch::sessions(number(1), &mut http_get).expect("sessions") {
                println!(
                    "{:>5}  {}  {}",
                    session.session_key,
                    &session.date_start[..16],
                    session.session_name
                );
            }
        }
        Some("drivers") => {
            for driver in fetch::drivers(number(1), &mut http_get).expect("drivers") {
                println!(
                    "{:>3}  {}  {}  {}",
                    driver.driver_number,
                    driver.name_acronym,
                    driver.full_name,
                    driver.team_name.unwrap_or_default()
                );
            }
        }
        Some("import") => {
            let store_dir: PathBuf = PathBuf::from(arg(1).unwrap_or_else(|| usage()));
            let session: u32 = number(2);
            let driver: u16 = number(3) as u16;
            let cut: SectorCut = match arg(4).unwrap_or("lines") {
                "lines" => SectorCut::Lines,
                "official" => SectorCut::Official,
                _ => usage(),
            };
            import(&store_dir, session, driver, cut);
        }
        _ => usage(),
    }
}

fn import(store_dir: &Path, session: u32, driver: u16, cut: SectorCut) {
    let downloaded: usize = fetch::fetch(Path::new(CACHE), session, driver).expect("fetch");
    println!("fetched {downloaded} new files into {CACHE}/{session}/");

    let store: Store = Store::open(store_dir, Config::default()).expect("open the store");
    match import_openf1(&store, Path::new(CACHE), session, driver, cut) {
        Ok(summary) => println!(
            "imported: {} laps ({} complete), {} chunks, {} KB{}",
            summary.laps,
            summary.complete_laps,
            summary.chunks,
            summary.bytes / 1024,
            if summary.wrote_session {
                ", new session"
            } else {
                ""
            }
        ),
        Err(F1ImportError::AlreadyImported) => println!("already in the store"),
        Err(error) => {
            eprintln!("failed: {error:?}");
            std::process::exit(1);
        }
    }

    // the driver's 0x04, read back the way the app will
    let bytes: Vec<u8> = store
        .get(&f1_driver_key(session, driver))
        .expect("read the driver")
        .expect("the driver is in the store");
    let meta: F1DriverMeta = F1DriverMeta::decode(&bytes).expect("decode the driver");
    println!(
        "{} ({}), cut: {}",
        meta.full_name,
        meta.team_name.unwrap_or_default(),
        meta.sector_cut
    );
    for lap in meta.laps.iter().filter(|lap| lap.complete) {
        let sectors: String = lap
            .key_sector_times
            .iter()
            .flatten()
            .map(|time| format!("{time:.3}"))
            .collect::<Vec<String>>()
            .join(" / ");
        println!(
            "  lap {:>2}: {:.3} s  ({sectors})",
            lap.number,
            lap.lap_time.unwrap_or_default()
        );
    }
}

fn usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}
