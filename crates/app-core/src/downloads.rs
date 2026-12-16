// OpenF1 in the app: the lists to pick from (sessions at a circuit, drivers of a session), and
// a driver downloaded + bulk loaded on a thread of its own, so the user keeps picking their own
// lap meanwhile. the UI asks for `list()` every half second to show the progress
//
//   downloading 2 / 5  ->  importing  ->  done (laps)      or  failed (why)
//
// the download goes through `get` (racedata's fetch.rs): the app passes http_get, the tests a
// fake that serves the saved session
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

use lsm_kv::store::Store;
use racedata::openf1::fetch::{FetchError, drivers, fetch_with, files, sessions_at};
use racedata::openf1::import::import_openf1;
use racedata::openf1::time::parse_date;
use racedata::openf1::types::{Driver, Session};
use racedata::read::read_f1_driver;
use serde::Serialize;

use crate::AppError;

// OpenF1 has car data from 2023 on: older sessions are left out of the picker
pub const FIRST_YEAR: i32 = 2023;

// a download for the background thread: Send, so it can move there
pub type SendGet = Box<dyn FnMut(&str) -> Result<String, FetchError> + Send>;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DownloadState {
    // files saved so far, of how many (a driver is 5 files; saved ones count as done)
    Downloading { done: usize, of: usize },
    // the bulk load into the store
    Importing,
    Done { laps: usize },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Download {
    pub session_key: u32,
    pub driver_number: u16,
    #[serde(flatten)]
    pub state: DownloadState,
}

// an F1 session in the picker
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct F1Session {
    pub session_key: u32,
    pub session_name: String,
    pub year: i32,
    pub date_start: String,
    pub circuit_name: String,
}

// a driver of an F1 session in the picker
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct F1Driver {
    pub driver_number: u16,
    pub full_name: String,
    pub acronym: String,
    pub team: Option<String>,
}

// every session at a circuit from FIRST_YEAR on that has started by now_us (unix us), the newest
// first. OpenF1 lists the weekends still to come too, with no drivers or data yet
pub fn f1_sessions(
    circuit: u32,
    now_us: i64,
    get: &mut dyn FnMut(&str) -> Result<String, FetchError>,
) -> Result<Vec<F1Session>, AppError> {
    let started = |s: &Session| parse_date(&s.date_start).is_none_or(|start| start <= now_us);
    let mut list: Vec<F1Session> = sessions_at(circuit, get)?
        .into_iter()
        .filter(|s: &Session| s.year >= FIRST_YEAR && started(s))
        .map(|s| F1Session {
            session_key: s.session_key,
            session_name: s.session_name,
            year: s.year,
            date_start: s.date_start,
            circuit_name: s.circuit_short_name,
        })
        .collect();
    list.sort_by(|a, b| b.date_start.cmp(&a.date_start));
    Ok(list)
}

// every driver of a session, by car number
pub fn f1_drivers(
    session: u32,
    get: &mut dyn FnMut(&str) -> Result<String, FetchError>,
) -> Result<Vec<F1Driver>, AppError> {
    let mut list: Vec<F1Driver> = drivers(session, get)?
        .into_iter()
        .map(|d: Driver| F1Driver {
            driver_number: d.driver_number,
            full_name: d.full_name,
            acronym: d.name_acronym,
            team: d.team_name,
        })
        .collect();
    list.sort_by_key(|d| d.driver_number);
    list.dedup_by_key(|d| d.driver_number);
    Ok(list)
}

// the downloads of this run of the app. shared with the threads doing them
#[derive(Debug, Clone, Default)]
pub struct Downloads {
    jobs: Arc<Mutex<BTreeMap<(u32, u16), DownloadState>>>,
}

fn jobs(
    map: &Mutex<BTreeMap<(u32, u16), DownloadState>>,
) -> MutexGuard<'_, BTreeMap<(u32, u16), DownloadState>> {
    // a thread that panicked mid-update leaves a state that's still readable
    map.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Downloads {
    pub fn new() -> Downloads {
        Downloads::default()
    }

    // every download started this run, by session and driver
    pub fn list(&self) -> Vec<Download> {
        jobs(&self.jobs)
            .iter()
            .map(|((session_key, driver_number), state)| Download {
                session_key: *session_key,
                driver_number: *driver_number,
                state: state.clone(),
            })
            .collect()
    }

    pub fn state(&self, session: u32, driver: u16) -> Option<DownloadState> {
        jobs(&self.jobs).get(&(session, driver)).cloned()
    }

    // downloads a driver into the cache at root and bulk loads it, on a new thread. None (and
    // nothing started) when it's already running or done. a failed one can be started again.
    // a driver already in the store is done straight away
    pub fn start(
        &self,
        store: Arc<Store>,
        root: PathBuf,
        session: u32,
        driver: u16,
        get: SendGet,
    ) -> Option<JoinHandle<()>> {
        {
            let mut map = jobs(&self.jobs);
            match map.get(&(session, driver)) {
                Some(DownloadState::Failed { .. }) | None => {}
                Some(_) => return None,
            }
            if let Ok(meta) = read_f1_driver(&store, session, driver) {
                map.insert(
                    (session, driver),
                    DownloadState::Done {
                        laps: meta.laps.len(),
                    },
                );
                return None;
            }
            let of: usize = files(&root, session, driver).len();
            let done: usize = saved(&root, session, driver);
            map.insert((session, driver), DownloadState::Downloading { done, of });
        }
        let shared: Arc<Mutex<BTreeMap<(u32, u16), DownloadState>>> = self.jobs.clone();
        Some(std::thread::spawn(move || {
            let state: DownloadState = run(&shared, &store, &root, session, driver, get);
            jobs(&shared).insert((session, driver), state);
        }))
    }
}

// how many of a driver's files are in the cache already
fn saved(root: &Path, session: u32, driver: u16) -> usize {
    files(root, session, driver)
        .iter()
        .filter(|(path, _)| path.exists())
        .count()
}

fn run(
    shared: &Mutex<BTreeMap<(u32, u16), DownloadState>>,
    store: &Store,
    root: &Path,
    session: u32,
    driver: u16,
    mut get: SendGet,
) -> DownloadState {
    let of: usize = files(root, session, driver).len();
    let mut done: usize = saved(root, session, driver);
    // each finished download moves the count on
    let mut counting = |url: &str| -> Result<String, FetchError> {
        let body: Result<String, FetchError> = get(url);
        if body.is_ok() {
            done += 1;
            jobs(shared).insert((session, driver), DownloadState::Downloading { done, of });
        }
        body
    };
    if let Err(error) = fetch_with(root, session, driver, &mut counting) {
        return DownloadState::Failed {
            message: AppError::from(error).message,
        };
    }
    jobs(shared).insert((session, driver), DownloadState::Importing);
    match import_openf1(store, root, session, driver) {
        Ok(summary) => DownloadState::Done { laps: summary.laps },
        Err(error) => DownloadState::Failed {
            message: AppError::from(error).message,
        },
    }
}

#[cfg(test)]
mod tests;
