//! compares two laps from a store and prints what the comparison screen will show, as text:
//! lap times, the segment bar, the map fit (sim vs F1), and each corner of the target lap.
//! for checking racedata::compare on real laps (md/COMPARE.md)
//!
//! run with (in Docker, from the repo root):
//!   cargo run -p racedata --example compare -- <store dir> <target> <comparison>
//! a lap is 4 words:  sim <session id> <driver id> <lap>   or   f1 <session key> <driver> <lap>
//!   cargo run -p racedata --example compare -- crates/racedata/data/store sim 1794869519 123456 2 f1 9135 1 21
//! the ids are in the export command's list (cargo run -p racedata --example export -- <store dir>)
//! a 10th word writes the whole comparison as JSON there too (what the app gets), for a closer look

use std::path::Path;

use lsm_kv::config::Config;
use lsm_kv::manifest::MANIFEST_FILE_NAME;
use lsm_kv::store::Store;
use racedata::compare::points::{BRAKE_PAIR_M, nearest};
use racedata::compare::{Comparison, LapInput, compare};
use racedata::read::{list_f1, read_f1_lap, read_lap, read_session};

const USAGE: &str = "usage: compare <store dir> <sim|f1> <session> <driver> <lap> <sim|f1> <session> <driver> <lap> [json file]";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() != 9 && args.len() != 10 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let store: Store = open_existing(Path::new(&args[0]));
    let target: LapInput = lap_input(&store, &args[1..5]);
    let comparison: LapInput = lap_input(&store, &args[5..9]);
    let result: Comparison = compare(&target, &comparison).unwrap_or_else(|error| {
        eprintln!("can't compare: {error:?}");
        std::process::exit(1);
    });
    print(&result);
    if let Some(file) = args.get(9) {
        let json: String = serde_json::to_string(&result).expect("comparison as JSON");
        std::fs::write(file, json).expect("write the JSON");
        println!("\nwrote {file}");
    }
}

// the store must already exist: Store::open would make a new, empty one at a mistyped path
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

fn number<T: std::str::FromStr>(text: &str, what: &str) -> T {
    text.parse().unwrap_or_else(|_| {
        eprintln!("{what} must be a number, got {text}\n{USAGE}");
        std::process::exit(2);
    })
}

// sim <session> <driver> <lap>  or  f1 <session> <driver> <lap>
fn lap_input(store: &Store, words: &[String]) -> LapInput {
    let session: u32 = number(&words[1], "the session");
    let lap: u16 = number(&words[3], "the lap");
    match words[0].as_str() {
        "sim" => {
            let driver: u32 = number(&words[2], "the driver");
            let meta = read_session(store, session, driver).expect("read the sim session");
            LapInput::sim(
                &meta,
                read_lap(store, session, driver, lap).expect("read the sim lap"),
            )
        }
        "f1" => {
            let driver: u16 = number(&words[2], "the driver");
            let entry = list_f1(store)
                .expect("list F1 drivers")
                .into_iter()
                .find(|e| e.session.session_key == session && e.driver.driver_number == driver)
                .unwrap_or_else(|| {
                    eprintln!("no F1 driver {driver} in session {session}");
                    std::process::exit(1);
                });
            LapInput::f1(
                &entry,
                read_f1_lap(store, session, driver, lap).expect("read the F1 lap"),
            )
        }
        other => {
            eprintln!("a lap starts with sim or f1, got {other}\n{USAGE}");
            std::process::exit(2);
        }
    }
}

fn print(result: &Comparison) {
    let (t, c) = (&result.target, &result.comparison);
    println!("target:     {} ({:.3} s)", t.label, t.lap_time);
    println!("comparison: {} ({:.3} s)", c.label, c.lap_time);
    println!(
        "on {:.1} m, a point every {} m",
        result.track_length_m, result.step_m
    );

    // the top bar: above 0 the target lost time there
    println!();
    println!(
        "{:<12} {:>9} {:>9} {:>9}",
        "segment", "target", "compare", "diff"
    );
    for segment in std::iter::once(&result.full_track).chain(&result.segments) {
        println!(
            "{:<12} {:>9.3} {:>9.3} {:>+9.3}",
            segment.name, segment.target, segment.comparison, segment.difference
        );
    }

    println!();
    for (who, lap) in [("target", t), ("comparison", c)] {
        match lap.map.as_ref().and_then(|map| map.fit.as_ref()) {
            Some(fit) => println!(
                "{who}'s line was fitted onto the other's: turned {:.2} deg{}, lines {:.2} m apart (rms)",
                fit.rotation_deg,
                if fit.mirrored { ", flipped" } else { "" },
                fit.rms_m
            ),
            None if lap.map.is_none() => println!("{who} has no map"),
            None => {}
        }
    }

    // each corner of the target: speeds, the line, where each car braked before it
    println!();
    println!(
        "{:>7} {:>9} {:>9} {:>10} {:>9} {:>18}",
        "corner", "target", "compare", "line", "radius", "braking t / c"
    );
    for corner in &result.corners {
        let i: usize = (*corner / result.step_m).round() as usize;
        let speed = |lap: &racedata::compare::ComparedLap| -> f64 {
            lap.channels.get("speed").map_or(f64::NAN, |s| s[i] * 3.6)
        };
        let line: String = result
            .line_distance
            .as_ref()
            .map_or(String::from("-"), |d| {
                let side: &str = if d[i] >= 0.0 { "L" } else { "R" };
                format!("{:.1} m {side}", d[i].abs())
            });
        let radius: String = t.turn_radius[i].map_or(String::from("-"), |r| format!("{r:.0} m"));
        // the target's last braking point before the corner, and the comparison's nearest one
        let braking: String = match t
            .braking
            .iter()
            .rev()
            .find(|b| **b < *corner && *corner - **b < 400.0)
        {
            Some(b) => match nearest(*b, &c.braking, BRAKE_PAIR_M) {
                Some(other) => format!("{b:.0} / {other:.0} m"),
                None => format!("{b:.0} / - m"),
            },
            None => String::from("-"),
        };
        println!(
            "{:>5.0} m {:>5.0} km/h {:>5.0} km/h {:>10} {:>9} {:>18}",
            corner,
            speed(t),
            speed(c),
            line,
            radius,
            braking
        );
    }
}
