//! imports .ibt files into a store, then reads each session's fastest lap back out of it.
//!
//! run with: cargo run -p racedata --example import -- <store dir> crates/racedata/data/<file>.ibt [more files]
//! e.g. the store dir crates/racedata/data/store (data/ is git ignored). run it twice: the
//! second time every file is "already in the store"

use std::path::Path;

use lsm_kv::config::Config;
use lsm_kv::store::{KeyValue, Store};
use racedata::chunk::Chunk;
use racedata::import::metadata::SessionMeta;
use racedata::import::{ImportError, ImportSummary, import_ibt};
use racedata::keys::{SIM_TELEMETRY, lap_range, session_key};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: import <store dir> <file.ibt> [more files]");
        std::process::exit(2);
    }

    let store: Store = Store::open(Path::new(&args[0]), Config::default()).expect("Open the store");
    for path in &args[1..] {
        match import_ibt(&store, Path::new(path)) {
            Ok(summary) => {
                println!("{path}");
                println!(
                    "imported: {} laps: ({} complete), chunks: {}, {} KB",
                    summary.laps,
                    summary.complete_laps,
                    summary.chunks,
                    summary.bytes / 1024
                );
                fastest(&store, &summary);
            }
            Err(ImportError::AlreadyImported) => println!("{path}: already in the store, skipped"),
            Err(error) => println!("{path}: failed: {error:?}"),
        }
    }
}

// the app's first read of a session (md/SCAN.md): the metadata, to find the fastest lap, then
// one scan for that lap's telemetry
fn fastest(store: &Store, summary: &ImportSummary) {
    let bytes: Vec<u8> = store
        .get(&session_key(summary.session_id, summary.driver_id))
        .unwrap()
        .unwrap();
    let meta: SessionMeta = SessionMeta::decode(&bytes).unwrap();
    let Some(lap) = meta
        .laps
        .iter()
        .filter(|lap| lap.complete)
        .min_by(|a, b| a.lap_time.unwrap().total_cmp(&b.lap_time.unwrap()))
    else {
        println!(" no complete lap");
        return;
    };

    let (start, end) = lap_range(
        SIM_TELEMETRY,
        summary.session_id,
        summary.driver_id,
        lap.number,
    );
    let entries: Vec<KeyValue> = store.scan(&start, &end).unwrap();
    let rows: usize = entries
        .iter()
        .map(|entry| Chunk::decode(&entry.value).unwrap().row_count())
        .sum();
    println!(
        " lap: {}, lap time: {:.3}, lap chunks: {}, session chunks: {}, rows: {}",
        lap.number,
        lap.lap_time.unwrap(),
        entries.len(),
        summary.chunks,
        rows
    );
}
