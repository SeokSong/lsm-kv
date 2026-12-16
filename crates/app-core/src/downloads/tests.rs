// written by Claude: the OpenF1 lists and the background download + import, with a fake OpenF1
// serving the saved session 9135 (driver 1). no network
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use lsm_kv::config::Config;
use racedata::read::list_f1;
use tempfile::TempDir;

use super::*;

const API: &str = "https://api.openf1.org/v1";

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../racedata/testdata/openf1")
}

fn saved(file: &str) -> String {
    std::fs::read_to_string(testdata().join(file)).unwrap()
}

// a 2025 session at Spa next to the saved 2023 one: listed first
const NEW_SESSION: &str = r#"{"session_key": 9999, "session_name": "Race", "session_type": "Race",
    "date_start": "2025-07-27T13:00:00+00:00", "circuit_key": 7, "circuit_short_name": "Spa-Francorchamps", "year": 2025}"#;

// a 2027 session at Spa, not held yet: the picker leaves it out (before NOW)
const FUTURE_SESSION: &str = r#"{"session_key": 92713215, "session_name": "Race", "session_type": "Race",
    "date_start": "2027-07-25T13:00:00+00:00", "circuit_key": 7, "circuit_short_name": "Spa-Francorchamps", "year": 2027}"#;

// "now" in the tests: 2026-12-16 00:00 UTC, unix us
const NOW: i64 = 1_797_379_200_000_000;

// a 2019 session at Spa: the picker leaves it out
const OLD_SESSION: &str = r#"{"session_key": 1, "session_name": "Race", "session_type": "Race",
    "date_start": "2019-09-01T13:10:00+00:00", "circuit_key": 7, "circuit_short_name": "Spa-Francorchamps", "year": 2019}"#;

// answers like OpenF1, from the saved files
fn fake(url: &str) -> Result<String, FetchError> {
    let one = |file: &str| {
        saved(file)
            .trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string()
    };
    let body: String = match url {
        u if u == format!("{API}/sessions?circuit_key=7") => {
            format!(
                "[{OLD_SESSION}, {}, {NEW_SESSION}, {FUTURE_SESSION}]",
                one("9135/session.json")
            )
        }
        u if u == format!("{API}/sessions?session_key=9135") => saved("9135/session.json"),
        u if u == format!("{API}/drivers?session_key=92713215") => {
            return Err(FetchError::NotFound { url: u.to_string() });
        }
        u if u == format!("{API}/drivers?session_key=9135") => saved("9135/drivers.json"),
        u if u == format!("{API}/laps?session_key=9135&driver_number=1") => {
            saved("9135/1/laps.json")
        }
        u if u == format!("{API}/car_data?session_key=9135&driver_number=1") => {
            saved("9135/1/car_data.json")
        }
        u if u == format!("{API}/location?session_key=9135&driver_number=1") => {
            saved("9135/1/location.json")
        }
        other => {
            return Err(FetchError::Http {
                url: other.to_string(),
                message: "404".to_string(),
            });
        }
    };
    Ok(body)
}

fn setup() -> (TempDir, Arc<Store>, PathBuf) {
    let dir: TempDir = TempDir::new().unwrap();
    let store: Store = Store::open(&dir.path().join("store"), Config::default()).unwrap();
    let root: PathBuf = dir.path().join("openf1");
    (dir, Arc::new(store), root)
}

// ---------- the lists ----------

#[test]
fn the_sessions_at_a_circuit_from_2023_on() {
    let list: Vec<F1Session> = f1_sessions(7, NOW, &mut fake).unwrap();
    let keys: Vec<u32> = list.iter().map(|s| s.session_key).collect();
    assert_eq!(keys, vec![9999, 9135]);
    assert_eq!(list[1].session_name, "Qualifying");
    assert_eq!(list[1].year, 2023);
}

#[test]
fn a_session_still_to_come_shows_once_it_starts() {
    let start: i64 = parse_date("2027-07-25T13:00:00+00:00").unwrap();
    let keys = |now: i64| -> Vec<u32> {
        f1_sessions(7, now, &mut fake)
            .unwrap()
            .iter()
            .map(|s| s.session_key)
            .collect()
    };
    assert!(!keys(start - 1).contains(&92713215));
    assert_eq!(keys(start)[0], 92713215);
}

#[test]
fn a_session_without_drivers_yet_has_none() {
    // OpenF1's 404, "No results found"
    assert!(f1_drivers(92713215, &mut fake).unwrap().is_empty());
}

#[test]
fn nothing_found_says_so() {
    let error: AppError = AppError::from(FetchError::NotFound {
        url: format!("{API}/laps?session_key=1"),
    });
    assert!(
        error.message.starts_with("OpenF1 has no data there (yet)"),
        "{}",
        error.message
    );
}

#[test]
fn the_drivers_of_a_session_by_number() {
    let list: Vec<F1Driver> = f1_drivers(9135, &mut fake).unwrap();
    let numbers: Vec<u16> = list.iter().map(|d| d.driver_number).collect();
    assert_eq!(numbers, vec![1, 16]);
    assert_eq!(list[0].acronym, "VER");
}

#[test]
fn a_driver_listed_twice_is_picked_once() {
    // a list with a driver in it twice still shows them once
    let mut twice = |url: &str| -> Result<String, FetchError> {
        let list: String = fake(url)?;
        let inner: &str = list.trim().trim_start_matches('[').trim_end_matches(']');
        Ok(format!("[{inner}, {inner}]"))
    };
    let list: Vec<F1Driver> = f1_drivers(9135, &mut twice).unwrap();
    let numbers: Vec<u16> = list.iter().map(|d| d.driver_number).collect();
    assert_eq!(numbers, vec![1, 16]);
}

#[test]
fn no_network_is_an_error_to_show() {
    let error: AppError = f1_sessions(99, NOW, &mut fake).unwrap_err();
    assert!(
        error.message.starts_with("OpenF1 didn't answer (404)"),
        "{}",
        error.message
    );
}

// ---------- the background download ----------

#[test]
fn a_driver_downloads_and_imports_in_the_background() {
    let (_dir, store, root) = setup();
    let downloads: Downloads = Downloads::new();
    let handle = downloads
        .start(store.clone(), root.clone(), 9135, 1, Box::new(fake))
        .unwrap();
    handle.join().unwrap();
    match downloads.state(9135, 1).unwrap() {
        DownloadState::Done { laps } => assert!(laps > 0),
        other => panic!("{other:?}"),
    }
    assert_eq!(list_f1(&store).unwrap().len(), 1);
    // the files are cached for next time
    assert!(root.join("9135").join("1").join("car_data.json").exists());
}

#[test]
fn the_progress_counts_the_files() {
    let (_dir, store, root) = setup();
    let downloads: Downloads = Downloads::new();
    let seen: Arc<Mutex<Vec<DownloadState>>> = Arc::new(Mutex::new(Vec::new()));
    let (watch, watched) = (downloads.clone(), seen.clone());
    // the fake writes down the state each time it's asked for a file
    let get: SendGet = Box::new(move |url: &str| {
        watched.lock().unwrap().push(watch.state(9135, 1).unwrap());
        fake(url)
    });
    downloads
        .start(store, root, 9135, 1, get)
        .unwrap()
        .join()
        .unwrap();
    let states: Vec<DownloadState> = seen.lock().unwrap().clone();
    let expected: Vec<DownloadState> = (0..5)
        .map(|done| DownloadState::Downloading { done, of: 5 })
        .collect();
    assert_eq!(states, expected);
}

#[test]
fn a_partly_cached_driver_counts_its_saved_files() {
    let (_dir, store, root) = setup();
    let (_other_dir, other_store, _) = setup();
    Downloads::new()
        .start(other_store, root.clone(), 9135, 1, Box::new(fake))
        .unwrap()
        .join()
        .unwrap();
    std::fs::remove_file(root.join("9135").join("1").join("location.json")).unwrap();
    let downloads: Downloads = Downloads::new();
    let seen: Arc<Mutex<Vec<DownloadState>>> = Arc::new(Mutex::new(Vec::new()));
    let (watch, watched) = (downloads.clone(), seen.clone());
    let get: SendGet = Box::new(move |url: &str| {
        watched.lock().unwrap().push(watch.state(9135, 1).unwrap());
        fake(url)
    });
    downloads
        .start(store, root, 9135, 1, get)
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![DownloadState::Downloading { done: 4, of: 5 }]
    );
    assert!(matches!(
        downloads.state(9135, 1),
        Some(DownloadState::Done { .. })
    ));
}

#[test]
fn a_failed_download_says_why_and_can_start_again() {
    let (_dir, store, root) = setup();
    let downloads: Downloads = Downloads::new();
    let offline: SendGet = Box::new(|url: &str| {
        Err(FetchError::Http {
            url: url.to_string(),
            message: "no network".to_string(),
        })
    });
    downloads
        .start(store.clone(), root.clone(), 9135, 1, offline)
        .unwrap()
        .join()
        .unwrap();
    match downloads.state(9135, 1).unwrap() {
        DownloadState::Failed { message } => assert!(message.contains("no network"), "{message}"),
        other => panic!("{other:?}"),
    }
    // started again with the network back
    downloads
        .start(store, root, 9135, 1, Box::new(fake))
        .unwrap()
        .join()
        .unwrap();
    assert!(matches!(
        downloads.state(9135, 1),
        Some(DownloadState::Done { .. })
    ));
}

#[test]
fn a_driver_already_in_the_store_is_done_without_downloading() {
    let (_dir, store, root) = setup();
    racedata::openf1::import::import_openf1(&store, &testdata(), 9135, 1).unwrap();
    let asked: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(0));
    let counter: Arc<AtomicUsize> = asked.clone();
    let get: SendGet = Box::new(move |url: &str| {
        counter.fetch_add(1, Ordering::SeqCst);
        fake(url)
    });
    let downloads: Downloads = Downloads::new();
    assert!(downloads.start(store, root, 9135, 1, get).is_none());
    assert!(matches!(
        downloads.state(9135, 1),
        Some(DownloadState::Done { .. })
    ));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_running_or_finished_download_isnt_started_twice() {
    let (_dir, store, root) = setup();
    let downloads: Downloads = Downloads::new();
    downloads
        .start(store.clone(), root.clone(), 9135, 1, Box::new(fake))
        .unwrap()
        .join()
        .unwrap();
    assert!(
        downloads
            .start(store, root, 9135, 1, Box::new(fake))
            .is_none()
    );
    assert_eq!(downloads.list().len(), 1);
}

#[test]
fn a_cached_driver_only_imports() {
    // the files are on disk from an earlier run: progress starts at 5 / 5, nothing is asked for
    let (_dir, store, root) = setup();
    let first: Downloads = Downloads::new();
    let (_dir2, other_store, _) = setup();
    first
        .start(other_store, root.clone(), 9135, 1, Box::new(fake))
        .unwrap()
        .join()
        .unwrap();
    let offline: SendGet = Box::new(|url: &str| panic!("asked for {url}"));
    let downloads: Downloads = Downloads::new();
    downloads
        .start(store, root, 9135, 1, offline)
        .unwrap()
        .join()
        .unwrap();
    assert!(matches!(
        downloads.state(9135, 1),
        Some(DownloadState::Done { .. })
    ));
}

#[test]
fn the_list_turns_into_json_for_the_ui() {
    let (_dir, store, root) = setup();
    let downloads: Downloads = Downloads::new();
    downloads
        .start(store, root, 9135, 1, Box::new(fake))
        .unwrap()
        .join()
        .unwrap();
    let json: serde_json::Value = serde_json::to_value(downloads.list()).unwrap();
    assert_eq!(json[0]["session_key"], 9135);
    assert_eq!(json[0]["driver_number"], 1);
    assert_eq!(json[0]["state"], "done");
    assert!(json[0]["laps"].as_u64().unwrap() > 0);
}
