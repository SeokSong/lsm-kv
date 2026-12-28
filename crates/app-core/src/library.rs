// the app's lists and actions, VRS's screens 1-3 (md-notes/vrs-ui-reference.md):
//   home        one row per track + car: sessions, laps, driving time, last driven, an outline
//   sessions    the sessions of one track + car
//   sim_laps / f1_laps    a session's laps for the lap picker
//   f1_stored   the F1 drivers already in the store (at one circuit, or all)
//   compare_laps, import_ibt, delete_sim
// everything here is Serialize: the Tauri commands hand it to the UI as JSON
use std::collections::BTreeMap;
use std::path::Path;

use lsm_kv::store::{DropInfo, Store};
use racedata::compare::points::to_xy;
use racedata::compare::{Comparison, LapInput, LapKey, Source, compare};
use racedata::delete::delete_sim_session;
use racedata::ibt::IbtFile;
use racedata::import::import_file;
use racedata::import::metadata::{LapMeta, SessionMeta};
use racedata::read::{
    F1Entry, LapData, list_f1, list_sessions, read_f1_lap, read_lap, read_session,
};
use racedata::track;
use serde::Serialize;

use crate::AppError;

// how many points a track outline has (a thumbnail, not the map)
pub const OUTLINE_POINTS: usize = 150;

// home: one track + car you've driven
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrackCar {
    pub track_id: u32,
    pub track_name: String,
    pub car: String,
    pub sessions: usize,
    pub laps: usize,
    // the timed laps added up, s
    pub driving_time_s: f64,
    // the newest session's start, unix seconds
    pub last_driven: i64,
    // the track's shape for a thumbnail: meters east / north, north up. empty: no lap to draw
    pub outline: Vec<[f64; 2]>,
}

// one session of a track + car
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SessionRow {
    pub session_id: u32,
    pub driver_id: u32,
    // unix seconds (an iRacing session's id is its start)
    pub started: i64,
    pub laps: usize,
    pub fastest: Option<f64>,
    pub driving_time_s: f64,
}

// one lap in the lap picker
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapRow {
    pub number: u16,
    pub lap_time: Option<f64>,
    pub complete: bool,
    pub pit_lap: bool,
    pub sector_times: Option<Vec<f64>>,
}

// an F1 driver already in the store
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct F1Stored {
    pub session_key: u32,
    pub session_name: String,
    pub year: i32,
    pub circuit_key: u32,
    pub circuit_name: String,
    pub driver_number: u16,
    pub full_name: String,
    pub acronym: String,
    pub team: Option<String>,
    pub laps: usize,
}

// what an import did
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Imported {
    pub session_id: u32,
    pub driver_id: u32,
    // iRacing's track id: the app builds the track's edges for it next
    pub track_id: u32,
    pub track_name: String,
    pub car: String,
    pub laps: usize,
}

fn lap_rows(laps: &[LapMeta]) -> Vec<LapRow> {
    laps.iter()
        .map(|lap| LapRow {
            number: lap.number,
            lap_time: lap.lap_time,
            complete: lap.complete,
            pit_lap: lap.pit_lap,
            sector_times: lap.key_sector_times.clone(),
        })
        .collect()
}

fn driving_time(laps: &[LapMeta]) -> f64 {
    laps.iter().filter_map(|lap| lap.lap_time).sum()
}

fn fastest(laps: &[LapMeta]) -> Option<f64> {
    laps.iter()
        .filter(|lap| lap.complete && !lap.pit_lap)
        .filter_map(|lap| lap.lap_time)
        .min_by(f64::total_cmp)
}

// the track's shape from a session's first complete lap, OUTLINE_POINTS points
fn outline(store: &Store, session: &SessionMeta) -> Result<Vec<[f64; 2]>, AppError> {
    let Some(lap) = session.laps.iter().find(|lap| lap.complete) else {
        return Ok(Vec::new());
    };
    let data: LapData = read_lap(store, session.session_id, session.driver_id, lap.number)?;
    let find = |name: &str| {
        data.position
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.values)
    };
    let (Some(lat), Some(lon)) = (find("lat"), find("lon")) else {
        return Ok(Vec::new());
    };
    if lat.is_empty() {
        return Ok(Vec::new());
    }
    let (x, y) = to_xy(lat, lon, lat[0], lon[0]);
    let every: usize = (x.len() / OUTLINE_POINTS).max(1);
    Ok(x.iter()
        .zip(&y)
        .step_by(every)
        .map(|(x, y)| [*x, *y])
        .collect())
}

// home: every track + car with sim sessions, the newest first
pub fn home(store: &Store) -> Result<Vec<TrackCar>, AppError> {
    let mut groups: BTreeMap<(u32, String), Vec<SessionMeta>> = BTreeMap::new();
    for session in list_sessions(store)? {
        groups
            .entry((session.track_id, session.car.clone()))
            .or_default()
            .push(session);
    }
    let mut rows: Vec<TrackCar> = Vec::new();
    for ((track_id, car), sessions) in groups {
        let newest: &SessionMeta = sessions
            .iter()
            .max_by_key(|s| s.session_id)
            .expect("a group has a session");
        rows.push(TrackCar {
            track_id,
            track_name: newest.track_display_name.clone(),
            car,
            sessions: sessions.len(),
            laps: sessions.iter().map(|s| s.laps.len()).sum(),
            driving_time_s: sessions.iter().map(|s| driving_time(&s.laps)).sum(),
            last_driven: i64::from(newest.session_id),
            outline: outline(store, newest)?,
        });
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.last_driven));
    Ok(rows)
}

// the sessions of one track + car, the newest first
pub fn sessions(store: &Store, track_id: u32, car: &str) -> Result<Vec<SessionRow>, AppError> {
    let mut rows: Vec<SessionRow> = list_sessions(store)?
        .into_iter()
        .filter(|s| s.track_id == track_id && s.car == car)
        .map(|s| SessionRow {
            session_id: s.session_id,
            driver_id: s.driver_id,
            started: i64::from(s.session_id),
            laps: s.laps.len(),
            fastest: fastest(&s.laps),
            driving_time_s: driving_time(&s.laps),
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.started));
    Ok(rows)
}

pub fn sim_laps(store: &Store, session: u32, driver: u32) -> Result<Vec<LapRow>, AppError> {
    Ok(lap_rows(&read_session(store, session, driver)?.laps))
}

pub fn f1_laps(store: &Store, session: u32, driver: u16) -> Result<Vec<LapRow>, AppError> {
    let entry: F1Entry = f1_entry(store, session, driver)?;
    Ok(lap_rows(&entry.driver.laps))
}

// the OpenF1 circuit of an iRacing track, from the track table. None: no F1 data for it
pub fn circuit_for_track(track_id: u32) -> Option<u32> {
    track::by_iracing_id(track_id).and_then(|track| track.openf1_circuit_key)
}

// the F1 drivers in the store, at one circuit or everywhere. newest session first
pub fn f1_stored(store: &Store, circuit: Option<u32>) -> Result<Vec<F1Stored>, AppError> {
    let mut rows: Vec<F1Stored> = list_f1(store)?
        .into_iter()
        .filter(|e| circuit.is_none_or(|c| e.session.circuit_key == c))
        .map(|e| F1Stored {
            session_key: e.session.session_key,
            session_name: e.session.session_name,
            year: e.session.year,
            circuit_key: e.session.circuit_key,
            circuit_name: e.session.circuit_short_name,
            driver_number: e.driver.driver_number,
            full_name: e.driver.full_name,
            acronym: e.driver.name_acronym,
            team: e.driver.team_name,
            laps: e.driver.laps.len(),
        })
        .collect();
    rows.sort_by(|a, b| {
        b.session_key
            .cmp(&a.session_key)
            .then(a.driver_number.cmp(&b.driver_number))
    });
    Ok(rows)
}

fn f1_entry(store: &Store, session: u32, driver: u16) -> Result<F1Entry, AppError> {
    list_f1(store)?
        .into_iter()
        .find(|e| e.session.session_key == session && e.driver.driver_number == driver)
        .ok_or_else(|| AppError::new("that F1 driver isn't in the database"))
}

fn lap_input(store: &Store, key: &LapKey) -> Result<LapInput, AppError> {
    match key.source {
        Source::Sim => {
            let session: SessionMeta = read_session(store, key.session, key.driver)?;
            let data: LapData = read_lap(store, key.session, key.driver, key.lap)?;
            Ok(LapInput::sim(&session, data))
        }
        Source::F1 => {
            let driver: u16 = u16::try_from(key.driver)
                .map_err(|_| AppError::new("an F1 driver number is below 65536"))?;
            let entry: F1Entry = f1_entry(store, key.session, driver)?;
            let data: LapData = read_f1_lap(store, key.session, driver, key.lap)?;
            Ok(LapInput::f1(&entry, data))
        }
    }
}

// the comparison screen's data: both laps read from the store, then racedata::compare (which
// refuses a lap against itself)
pub fn compare_laps(
    store: &Store,
    target: &LapKey,
    comparison: &LapKey,
) -> Result<Comparison, AppError> {
    Ok(compare(
        &lap_input(store, target)?,
        &lap_input(store, comparison)?,
    )?)
}

// an .ibt file from the disk into the store, one bulk load
pub fn import_ibt(store: &Store, path: &Path) -> Result<Imported, AppError> {
    let file: IbtFile = IbtFile::open(path)?;
    let summary = import_file(store, &file)?;
    let session: SessionMeta = read_session(store, summary.session_id, summary.driver_id)?;
    Ok(Imported {
        session_id: summary.session_id,
        driver_id: summary.driver_id,
        track_id: session.track_id,
        track_name: session.track_display_name,
        car: session.car,
        laps: summary.laps,
    })
}

// what a delete freed
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Deleted {
    pub files: usize,
    pub bytes: u64,
}

// one sim session out of the store, its files dropped (md/DELETE.md)
pub fn delete_sim(store: &Store, session: u32, driver: u32) -> Result<Deleted, AppError> {
    let info: DropInfo = delete_sim_session(store, session, driver)?;
    Ok(Deleted {
        files: info.files,
        bytes: info.bytes,
    })
}

#[cfg(test)]
mod tests;
