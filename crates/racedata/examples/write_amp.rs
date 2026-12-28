//! write amplification: one OpenF1 session (every driver) loaded twice, into two new stores.
//!   puts: one put per chunk, in about the order the data arrives live (lap by lap, sector by
//!         sector, every car), with a 4 MiB memtable so it flushes and compacts. then compact_now
//!   bulk: one bulk load per driver, the way the import does it
//! then every key is read back from both. md/COMPACTION.md "Write amplification" has the results
//!
//! run with (in Docker, from the repo root):
//!   cargo run --release -p racedata --example write_amp -- <out dir> [session]
//! session defaults to 9141 (2023 Belgian GP, race). <out dir> must not exist yet.
//! downloads are cached in crates/racedata/data/openf1/ (git ignored), one request every 3 s
//! (OpenF1's free API, kept well under its rate limit)

use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use lsm_kv::config::Config;
use lsm_kv::store::{Store, StoreStats};
use racedata::openf1::fetch::{self, FetchError, http_get};
use racedata::openf1::import::{F1ImportError, openf1_chunks};

const CACHE: &str = "crates/racedata/data/openf1";
const REQUEST_GAP: Duration = Duration::from_secs(3);
const MEMTABLE_BYTES: usize = 4 * 1024 * 1024;

type Records = Vec<(Vec<u8>, Vec<u8>)>;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first().map(PathBuf::from) else {
        eprintln!("usage: write_amp <out dir> [session]");
        std::process::exit(2);
    };
    let session: u32 = args
        .get(1)
        .map_or(9141, |text| text.parse().expect("session"));
    assert!(!out.exists(), "{} exists already", out.display());
    let root: &Path = Path::new(CACHE);

    // every driver's chunks. a request only goes out for a file that isn't cached
    let mut last_request: Option<Instant> = None;
    let mut get = |address: &str| -> Result<String, FetchError> {
        if let Some(at) = last_request {
            thread::sleep(REQUEST_GAP.saturating_sub(at.elapsed()));
        }
        last_request = Some(Instant::now());
        eprintln!("GET {address}");
        http_get(address)
    };
    let drivers = fetch::drivers(session, &mut get).expect("drivers");
    let mut by_driver: Vec<(u16, Records)> = Vec::new();
    for driver in &drivers {
        fetch::fetch_with(root, session, driver.driver_number, &mut get).expect("fetch");
        match openf1_chunks(root, session, driver.driver_number) {
            Ok(chunks) => by_driver.push((driver.driver_number, chunks.chunks)),
            // no laps: didn't start
            Err(F1ImportError::NoLaps) => eprintln!("driver {}: no laps", driver.driver_number),
            Err(error) => panic!("driver {}: {error:?}", driver.driver_number),
        }
    }

    let all: Records = by_driver
        .iter()
        .flat_map(|(_, records)| records.clone())
        .collect();
    let user_bytes: u64 = all.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
    println!(
        "session {session}: {} drivers, {} chunks, {:.1} MB of keys + values",
        by_driver.len(),
        all.len(),
        mb(user_bytes)
    );

    let puts: Run = run_puts(&out.join("puts"), &all);
    let bulk: Run = run_bulk(&out.join("bulk"), &by_driver);

    // same answers for every key
    let puts_store: Store = Store::open(&out.join("puts"), config()).expect("open puts");
    let bulk_store: Store = Store::open(&out.join("bulk"), config()).expect("open bulk");
    let mut same: usize = 0;
    for (key, value) in &all {
        let a: Option<Vec<u8>> = puts_store.get(key).expect("get");
        let b: Option<Vec<u8>> = bulk_store.get(key).expect("get");
        if a.as_ref() == Some(value) && b.as_ref() == Some(value) {
            same += 1;
        }
    }

    println!();
    println!("| Measure | Puts | Bulk load |");
    println!("|---|---|---|");
    println!(
        "| Total time | {:.1} s | {:.2} s |",
        puts.time.as_secs_f64(),
        bulk.time.as_secs_f64()
    );
    println!("| WAL fsyncs | {} (one per put) | 0 |", all.len());
    println!(
        "| Bytes written | {:.1} MB (WAL {:.1} + flushes {:.1} + compaction {:.1}) | {:.1} MB |",
        mb(puts.written()),
        mb(puts.stats.wal_bytes),
        mb(puts.stats.flushed_bytes),
        mb(puts.stats.compaction_bytes_written),
        mb(bulk.written())
    );
    println!(
        "| Write amplification | {:.2} | {:.2} |",
        puts.written() as f64 / user_bytes as f64,
        bulk.written() as f64 / user_bytes as f64
    );
    println!(
        "| Compactions (trivial moves) | {} ({}) | {} ({}) |",
        puts.stats.compactions,
        puts.stats.trivial_moves,
        bulk.stats.compactions,
        bulk.stats.trivial_moves
    );
    println!(
        "| Files per level after, L0-L6 | {:?} | {:?} |",
        puts.levels, bulk.levels
    );
    println!(
        "| Same answers for every key | {same} / {} | {same} / {} |",
        all.len(),
        all.len()
    );
}

struct Run {
    time: Duration,
    // ingested bytes for bulk load, 0 for puts
    ingest_bytes: u64,
    // flushes and compactions of both opens added up
    stats: StoreStats,
    levels: Vec<usize>,
}

impl Run {
    fn written(&self) -> u64 {
        self.stats.wal_bytes
            + self.ingest_bytes
            + self.stats.flushed_bytes
            + self.stats.compaction_bytes_written
    }
}

fn config() -> Config {
    let mut config: Config = Config::default();
    config.memtable.flush_threshold_bytes = MEMTABLE_BYTES;
    // compaction only at compact_now, the way the numbers in md/COMPACTION.md were measured.
    // with the thread it may compact in between, and the totals depend on timing
    config.compaction.auto = false;
    config
}

// one put per chunk, sorted the way live data comes in: lap, sector, chunk, then telemetry
// and position of every car. keys are namespace | session 4 | driver 2 | lap 2 | sector | chunk 2
fn run_puts(dir: &Path, all: &Records) -> Run {
    let mut live: Records = all.clone();
    live.sort_by(|(a, _), (b, _)| {
        (&a[7..9], a[9], &a[10..12], a[0], &a[5..7]).cmp(&(
            &b[7..9],
            b[9],
            &b[10..12],
            b[0],
            &b[5..7],
        ))
    });
    let started: Instant = Instant::now();
    let store: Store = Store::open(dir, config()).expect("open");
    for (key, value) in live {
        store.put(key, value).expect("put");
    }
    // waits for the queued flushes. the last memtable stays in the WAL, a reopen replays it
    store.close().expect("close");
    let first: StoreStats = store.stats();
    drop(store);
    let store: Store = Store::open(dir, config()).expect("reopen");
    store.compact_now().expect("compact");
    let time: Duration = started.elapsed();
    let second: StoreStats = store.stats();

    let mut stats: StoreStats = first;
    stats.wal_bytes += second.wal_bytes;
    stats.flushes += second.flushes;
    stats.flushed_bytes += second.flushed_bytes;
    stats.compactions += second.compactions;
    stats.trivial_moves += second.trivial_moves;
    stats.compaction_bytes_read += second.compaction_bytes_read;
    stats.compaction_bytes_written += second.compaction_bytes_written;
    Run {
        time,
        ingest_bytes: 0,
        stats,
        levels: store.level_counts(),
    }
}

// one bulk load per driver, keys already in order (telemetry then position)
fn run_bulk(dir: &Path, by_driver: &[(u16, Records)]) -> Run {
    let started: Instant = Instant::now();
    let store: Store = Store::open(dir, config()).expect("open");
    let mut ingest_bytes: u64 = 0;
    for (_, records) in by_driver {
        let mut ingest = store.begin_ingest().expect("begin");
        for (key, value) in records {
            ingest.put(key.clone(), value.clone()).expect("ingest put");
        }
        ingest_bytes += ingest.commit().expect("commit").bytes;
    }
    store.compact_now().expect("compact");
    let time: Duration = started.elapsed();
    Run {
        time,
        ingest_bytes,
        stats: store.stats(),
        levels: store.level_counts(),
    }
}

fn mb(bytes: u64) -> f64 {
    bytes as f64 / 1_000_000.0
}
