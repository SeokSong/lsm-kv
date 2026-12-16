// downloads from OpenF1 (md/OPENF1.md "Fetch"): the lists to pick a session and a driver from, and
// one driver's five files into the cache layout CachedSession::load reads. the download itself is
// passed in as `get`: the app passes http_get, the tests a fake that serves the saved session
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::openf1::types::{Driver, Session};

pub const API: &str = "https://api.openf1.org/v1";

// what downloading `url` gave back: the body as text
pub type Get<'a> = dyn FnMut(&str) -> Result<String, FetchError> + 'a;

#[derive(Debug)]
pub enum FetchError {
    // 404: OpenF1's "No results found" (drivers of a session not held yet). a list reads it
    // as empty, a driver's file download as an error (an empty file would never be fetched again)
    NotFound {
        url: String,
    },
    // no answer, or not a 200 (rate limited, no network): which URL and what happened
    Http {
        url: String,
        message: String,
    },
    // saving a file in the cache failed
    Io {
        path: PathBuf,
        error: std::io::Error,
    },
    // a list that isn't the JSON we expect
    Json {
        url: String,
        error: serde_json::Error,
    },
}

// meetings?year=Y: a race weekend
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Meeting {
    pub meeting_key: u32,
    pub meeting_name: String, // "Belgian Grand Prix"
    pub circuit_key: u32,
    pub circuit_short_name: String,
    pub country_name: String,
    pub date_start: String,
    pub year: i32,
}

// "https://api.openf1.org/v1/laps?session_key=9135&driver_number=1"
pub fn url(endpoint: &str, params: &[(&str, String)]) -> String {
    let query: String = params
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<String>>()
        .join("&");
    format!("{API}/{endpoint}?{query}")
}

// a driver's five files: (where it's saved, where it comes from), in this order
//   <root>/<session>/session.json             sessions?session_key=S
//   <root>/<session>/drivers.json             drivers?session_key=S
//   <root>/<session>/<driver>/laps.json       laps?session_key=S&driver_number=D
//   <root>/<session>/<driver>/car_data.json   car_data?...  (the same two parameters)
//   <root>/<session>/<driver>/location.json   location?...
pub fn files(root: &Path, session: u32, driver: u16) -> Vec<(PathBuf, String)> {
    let session_dir: PathBuf = root.join(session.to_string());
    let driver_dir: PathBuf = session_dir.join(driver.to_string());
    let session_key = || ("session_key", session.to_string());
    let driver_number = || ("driver_number", driver.to_string());
    vec![
        (
            session_dir.join("session.json"),
            url("sessions", &[session_key()]),
        ),
        (
            session_dir.join("drivers.json"),
            url("drivers", &[session_key()]),
        ),
        (
            driver_dir.join("laps.json"),
            url("laps", &[session_key(), driver_number()]),
        ),
        (
            driver_dir.join("car_data.json"),
            url("car_data", &[session_key(), driver_number()]),
        ),
        (
            driver_dir.join("location.json"),
            url("location", &[session_key(), driver_number()]),
        ),
    ]
}

// downloads the files that aren't saved yet. Ok(how many were downloaded)
pub fn fetch_with(
    root: &Path,
    session: u32,
    driver: u16,
    get: &mut Get,
) -> Result<usize, FetchError> {
    let io = |path: &Path| {
        let path: PathBuf = path.to_path_buf();
        move |error: std::io::Error| FetchError::Io { path, error }
    };
    let mut downloaded: usize = 0;
    for (path, address) in files(root, session, driver) {
        if path.exists() {
            continue; // saved before: OpenF1's history doesn't change
        }
        let body: String = get(&address)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(io(dir))?;
        }
        // a temp file, then a rename: a crash or a failed write never leaves a half file that
        // looks finished (and would never be fetched again)
        let tmp: PathBuf = path.with_extension("json.tmp");
        std::fs::write(&tmp, &body).map_err(io(&tmp))?;
        std::fs::rename(&tmp, &path).map_err(io(&path))?;
        downloaded += 1;
    }
    Ok(downloaded)
}

// the real thing: fetch_with over the network
pub fn fetch(root: &Path, session: u32, driver: u16) -> Result<usize, FetchError> {
    fetch_with(root, session, driver, &mut http_get)
}

// one GET with ureq, the body as text
pub fn http_get(address: &str) -> Result<String, FetchError> {
    let http = |message: String| FetchError::Http {
        url: address.to_string(),
        message,
    };
    let response = ureq::get(address).call().map_err(|error| match error {
        ureq::Error::Status(404, _) => FetchError::NotFound {
            url: address.to_string(),
        },
        error => http(error.to_string()),
    })?;
    response
        .into_string()
        .map_err(|error| http(error.to_string()))
}

// the race weekends of a year
pub fn meetings(year: i32, get: &mut Get) -> Result<Vec<Meeting>, FetchError> {
    list(url("meetings", &[("year", year.to_string())]), get)
}

// the sessions of a weekend (practice, qualifying, sprint, race)
pub fn sessions(meeting: u32, get: &mut Get) -> Result<Vec<Session>, FetchError> {
    list(
        url("sessions", &[("meeting_key", meeting.to_string())]),
        get,
    )
}

// every session held at a circuit (all years): the app's F1 picker, from the track
pub fn sessions_at(circuit: u32, get: &mut Get) -> Result<Vec<Session>, FetchError> {
    list(
        url("sessions", &[("circuit_key", circuit.to_string())]),
        get,
    )
}

// who drove in a session
pub fn drivers(session: u32, get: &mut Get) -> Result<Vec<Driver>, FetchError> {
    list(url("drivers", &[("session_key", session.to_string())]), get)
}

// downloads a list and reads it, any type serde can read (like read_json in types.rs). nothing
// found (404) is an empty list
fn list<T: serde::de::DeserializeOwned>(
    address: String,
    get: &mut Get,
) -> Result<Vec<T>, FetchError> {
    let body: String = match get(&address) {
        Err(FetchError::NotFound { .. }) => return Ok(Vec::new()),
        other => other?,
    };
    serde_json::from_str(&body).map_err(|error| FetchError::Json {
        url: address,
        error,
    })
}

#[cfg(test)]
mod tests;
