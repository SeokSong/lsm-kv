// OpenF1's JSON, and one driver's session loaded from the cache folder (md/OPENF1.md "Fetch"):
//   <root>/<session>/session.json, drivers.json
//   <root>/<session>/<driver>/laps.json, car_data.json, location.json
// only the fields we use are listed: serde skips the rest of each object
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::openf1::time::parse_date;

// sessions?session_key=S: a list with one session in it
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Session {
    pub session_key: u32,
    pub session_name: String, // "Qualifying", "Sprint", "Race", ...
    pub session_type: String,
    pub date_start: String,
    pub circuit_key: u32, // the track table's openf1_circuit_key
    pub circuit_short_name: String,
    pub year: i32,
}

// drivers?session_key=S: every driver of the session
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Driver {
    pub driver_number: u16,
    pub full_name: String,
    pub name_acronym: String,
    pub team_name: Option<String>,
}

// laps?session_key=S&driver_number=D. null in the JSON -> None (the out lap has no times)
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Lap {
    pub lap_number: u16,
    pub date_start: Option<String>,
    pub lap_duration: Option<f64>,
    pub duration_sector_1: Option<f64>,
    pub duration_sector_2: Option<f64>,
    pub duration_sector_3: Option<f64>,
    #[serde(default)] // a missing or null flag reads as false
    pub is_pit_out_lap: bool,
}

// car_data: ~3.7 Hz. km/h, 0..100 (brake is 0 / 100, now and then 104)
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CarSample {
    pub date: String,
    pub speed: f64,
    pub throttle: f64,
    pub brake: f64,
    pub n_gear: i32,
    pub rpm: f64,
    // null from 2026 on: the rules dropped DRS
    pub drs: Option<i32>,
}

// location: ~3.7 Hz, OpenF1's own x / y / z units
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LocationSample {
    pub date: String,
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

#[derive(Debug)]
pub enum OpenF1Error {
    // a cached file is missing or can't be read: which one
    Io {
        path: PathBuf,
        error: std::io::Error,
    },
    // a cached file isn't the JSON we expect
    Json {
        path: PathBuf,
        error: serde_json::Error,
    },
    // session.json is an empty list: OpenF1 doesn't know the session
    MissingSession(u32),
    // the driver isn't in drivers.json
    MissingDriver(u16),
    // a date parse_date can't read
    BadDate(String),
}

// one driver's session, every time already in unix microseconds
#[derive(Debug, Clone)]
pub struct CachedSession {
    pub session: Session,
    pub driver: Driver,
    pub laps: Vec<Lap>,
    pub car: Vec<CarSample>,
    pub location: Vec<LocationSample>,
    // session.date_start
    pub start_us: i64,
    // car_us[i] is car[i].date, location_us[i] is location[i].date
    pub car_us: Vec<i64>,
    pub location_us: Vec<i64>,
}

impl CachedSession {
    pub fn load(root: &Path, session: u32, driver: u16) -> Result<CachedSession, OpenF1Error> {
        let dir: PathBuf = root.join(session.to_string());
        let driver_dir: PathBuf = dir.join(driver.to_string());
        let sessions: Vec<Session> = read_json(dir.join("session.json"))?;
        let session_info: Session = sessions
            .into_iter()
            .next()
            .ok_or(OpenF1Error::MissingSession(session))?;

        let drivers: Vec<Driver> = read_json(dir.join("drivers.json"))?;
        let driver_info: Driver = drivers
            .into_iter()
            .find(|entry| entry.driver_number == driver)
            .ok_or(OpenF1Error::MissingDriver(driver))?;

        let laps: Vec<Lap> = read_json(driver_dir.join("laps.json"))?;
        let car: Vec<CarSample> = read_json(driver_dir.join("car_data.json"))?;
        let location: Vec<LocationSample> = read_json(driver_dir.join("location.json"))?;

        let start_us: i64 = to_us(&session_info.date_start)?;
        let car_us: Vec<i64> = car
            .iter()
            .map(|sample| to_us(&sample.date))
            .collect::<Result<Vec<i64>, OpenF1Error>>()?;
        let location_us: Vec<i64> = location
            .iter()
            .map(|sample| to_us(&sample.date))
            .collect::<Result<Vec<i64>, OpenF1Error>>()?;

        Ok(CachedSession {
            session: session_info,
            driver: driver_info,
            laps,
            car,
            location,
            start_us,
            car_us,
            location_us,
        })
    }
}

// reads a cached file as JSON into any type serde can read (T is picked by the caller's let)
fn read_json<T: serde::de::DeserializeOwned>(path: PathBuf) -> Result<T, OpenF1Error> {
    let text: String = std::fs::read_to_string(&path).map_err(|error| OpenF1Error::Io {
        path: path.clone(),
        error,
    })?;
    serde_json::from_str(&text).map_err(|error| OpenF1Error::Json { path, error })
}

// an OpenF1 date as unix microseconds
fn to_us(date: &str) -> Result<i64, OpenF1Error> {
    parse_date(date).ok_or_else(|| OpenF1Error::BadDate(date.to_string()))
}

#[cfg(test)]
mod tests;
