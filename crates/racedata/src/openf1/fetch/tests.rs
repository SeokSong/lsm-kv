// written by Claude from md/OPENF1.md "Fetch": the code in fetch.rs has to pass these. no
// network: a fake `get` serves the saved session and writes down every URL it was asked for
use super::*;
use crate::openf1::types::CachedSession;
use tempfile::TempDir;

const ROOT: &str = "https://api.openf1.org/v1";

fn testdata() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testdata")
        .join("openf1")
}

// answers like OpenF1 would, from the saved files, and keeps the URLs it was asked for
struct FakeOpenF1 {
    asked: Vec<String>,
}

impl FakeOpenF1 {
    fn new() -> FakeOpenF1 {
        FakeOpenF1 { asked: Vec::new() }
    }

    fn get(&mut self, url: &str) -> Result<String, FetchError> {
        self.asked.push(url.to_string());
        let saved = |file: &str| std::fs::read_to_string(testdata().join(file)).unwrap();
        let body: String = match url {
            u if u == format!("{ROOT}/sessions?session_key=9135") => saved("9135/session.json"),
            u if u == format!("{ROOT}/drivers?session_key=9135") => saved("9135/drivers.json"),
            u if u == format!("{ROOT}/laps?session_key=9135&driver_number=1") => {
                saved("9135/1/laps.json")
            }
            u if u == format!("{ROOT}/car_data?session_key=9135&driver_number=1") => {
                saved("9135/1/car_data.json")
            }
            u if u == format!("{ROOT}/location?session_key=9135&driver_number=1") => {
                saved("9135/1/location.json")
            }
            u if u == format!("{ROOT}/meetings?year=2023") => MEETINGS.to_string(),
            u if u == format!("{ROOT}/sessions?meeting_key=1216")
                || u == format!("{ROOT}/sessions?circuit_key=7") =>
            {
                format!(
                    "[{}]",
                    saved("9135/session.json")
                        .trim()
                        .trim_start_matches('[')
                        .trim_end_matches(']')
                )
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
}

const MEETINGS: &str = r#"[
  {"meeting_key": 1216, "meeting_name": "Belgian Grand Prix", "circuit_key": 7,
   "circuit_short_name": "Spa-Francorchamps", "country_name": "Belgium",
   "date_start": "2023-07-28T11:30:00+00:00", "year": 2023, "is_cancelled": false},
  {"meeting_key": 1217, "meeting_name": "Dutch Grand Prix", "circuit_key": 55,
   "circuit_short_name": "Zandvoort", "country_name": "Netherlands",
   "date_start": "2023-08-25T10:30:00+00:00", "year": 2023, "is_cancelled": false}
]"#;

// ---------- URLs and paths ----------

#[test]
fn a_url_is_the_endpoint_and_its_parameters() {
    assert_eq!(
        url("meetings", &[("year", "2023".to_string())]),
        format!("{ROOT}/meetings?year=2023")
    );
    assert_eq!(
        url(
            "laps",
            &[
                ("session_key", "9135".to_string()),
                ("driver_number", "1".to_string())
            ]
        ),
        format!("{ROOT}/laps?session_key=9135&driver_number=1")
    );
}

#[test]
fn the_five_files_of_a_driver_and_where_they_go() {
    // the cache layout CachedSession::load reads (md/OPENF1.md "Fetch")
    let root: &Path = Path::new("/cache");
    let got: Vec<(PathBuf, String)> = files(root, 9135, 1);
    let expected: Vec<(PathBuf, String)> = vec![
        (
            root.join("9135/session.json"),
            format!("{ROOT}/sessions?session_key=9135"),
        ),
        (
            root.join("9135/drivers.json"),
            format!("{ROOT}/drivers?session_key=9135"),
        ),
        (
            root.join("9135/1/laps.json"),
            format!("{ROOT}/laps?session_key=9135&driver_number=1"),
        ),
        (
            root.join("9135/1/car_data.json"),
            format!("{ROOT}/car_data?session_key=9135&driver_number=1"),
        ),
        (
            root.join("9135/1/location.json"),
            format!("{ROOT}/location?session_key=9135&driver_number=1"),
        ),
    ];
    assert_eq!(got, expected);
}

// ---------- fetching ----------

#[test]
fn a_fetch_saves_the_five_files_and_the_import_can_read_them() {
    let dir: TempDir = TempDir::new().unwrap();
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let downloaded: usize = fetch_with(dir.path(), 9135, 1, &mut |url| fake.get(url)).unwrap();
    assert_eq!(downloaded, 5);
    assert_eq!(fake.asked.len(), 5);
    // what the fetch saved loads exactly like the saved test session
    let fetched: CachedSession = CachedSession::load(dir.path(), 9135, 1).unwrap();
    let saved: CachedSession = CachedSession::load(&testdata(), 9135, 1).unwrap();
    assert_eq!(fetched.laps, saved.laps);
    assert_eq!(fetched.car_us, saved.car_us);
    assert_eq!(fetched.location_us, saved.location_us);
    assert_eq!(fetched.driver, saved.driver);
}

#[test]
fn files_already_saved_are_not_fetched_again() {
    let dir: TempDir = TempDir::new().unwrap();
    let mut first: FakeOpenF1 = FakeOpenF1::new();
    fetch_with(dir.path(), 9135, 1, &mut |url| first.get(url)).unwrap();

    let mut second: FakeOpenF1 = FakeOpenF1::new();
    let downloaded: usize = fetch_with(dir.path(), 9135, 1, &mut |url| second.get(url)).unwrap();
    assert_eq!(downloaded, 0);
    assert!(second.asked.is_empty(), "{:?}", second.asked);
}

#[test]
fn only_the_missing_files_are_fetched() {
    // session.json and drivers.json are shared by every driver of the session: a second driver
    // of the same session only needs his own three
    let dir: TempDir = TempDir::new().unwrap();
    let mut first: FakeOpenF1 = FakeOpenF1::new();
    fetch_with(dir.path(), 9135, 1, &mut |url| first.get(url)).unwrap();
    std::fs::remove_file(dir.path().join("9135/1/car_data.json")).unwrap();

    let mut again: FakeOpenF1 = FakeOpenF1::new();
    assert_eq!(
        fetch_with(dir.path(), 9135, 1, &mut |url| again.get(url)).unwrap(),
        1
    );
    assert_eq!(
        again.asked,
        vec![format!("{ROOT}/car_data?session_key=9135&driver_number=1")]
    );
}

#[test]
fn a_failed_download_saves_nothing_for_that_file_and_stops() {
    // driver 16 isn't served: his laps fail. what came before is kept, nothing half written
    let dir: TempDir = TempDir::new().unwrap();
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let result = fetch_with(dir.path(), 9135, 16, &mut |url| fake.get(url));
    assert!(
        matches!(&result, Err(FetchError::Http { url, .. }) if url.contains("laps")),
        "{result:?}"
    );
    assert!(dir.path().join("9135/session.json").exists());
    assert!(dir.path().join("9135/drivers.json").exists());
    let own: PathBuf = dir.path().join("9135/16");
    for name in ["laps.json", "car_data.json", "location.json"] {
        assert!(!own.join(name).exists(), "{name}");
    }
    // and no temp file left behind
    let leftovers: Vec<_> = std::fs::read_dir(&own)
        .map(|entries| entries.collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    // the session, asked for once
    assert_eq!(
        fake.asked
            .iter()
            .filter(|url| url.contains("sessions?"))
            .count(),
        1
    );
}

// ---------- the lists to pick from ----------

#[test]
fn the_weekends_of_a_year() {
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let list: Vec<Meeting> = meetings(2023, &mut |url| fake.get(url)).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].meeting_key, 1216);
    assert_eq!(list[0].meeting_name, "Belgian Grand Prix");
    assert_eq!(list[0].circuit_key, 7);
    assert_eq!(list[1].circuit_short_name, "Zandvoort");
}

#[test]
fn the_sessions_of_a_weekend() {
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let list: Vec<Session> = sessions(1216, &mut |url| fake.get(url)).unwrap();
    assert_eq!(list[0].session_key, 9135);
    assert_eq!(list[0].session_name, "Qualifying");
}

#[test]
fn the_sessions_at_a_circuit() {
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let list: Vec<Session> = sessions_at(7, &mut |url| fake.get(url)).unwrap();
    assert_eq!(list[0].session_key, 9135);
    assert_eq!(fake.asked, vec![format!("{ROOT}/sessions?circuit_key=7")]);
}

#[test]
fn the_drivers_of_a_session() {
    let mut fake: FakeOpenF1 = FakeOpenF1::new();
    let list: Vec<Driver> = drivers(9135, &mut |url| fake.get(url)).unwrap();
    let numbers: Vec<u16> = list.iter().map(|driver| driver.driver_number).collect();
    assert_eq!(numbers, vec![1, 16]);
}

#[test]
fn a_list_that_is_not_json_is_a_json_error_naming_the_url() {
    let result = meetings(
        2023,
        &mut |_url| Ok("<html>rate limited</html>".to_string()),
    );
    let Err(FetchError::Json { url, .. }) = result else {
        panic!("expected a json error, got {result:?}");
    };
    assert_eq!(url, format!("{ROOT}/meetings?year=2023"));
}

#[test]
fn nothing_found_is_an_empty_list() {
    // OpenF1 answers 404 for a session with no drivers yet (a race weekend still to come)
    let mut not_found = |url: &str| -> Result<String, FetchError> {
        Err(FetchError::NotFound {
            url: url.to_string(),
        })
    };
    assert!(drivers(92713215, &mut not_found).unwrap().is_empty());
    assert!(sessions_at(7, &mut not_found).unwrap().is_empty());
}

#[test]
fn nothing_found_for_a_drivers_file_is_an_error_and_saves_nothing() {
    let dir: TempDir = TempDir::new().unwrap();
    let mut not_found = |url: &str| -> Result<String, FetchError> {
        Err(FetchError::NotFound {
            url: url.to_string(),
        })
    };
    let result = fetch_with(dir.path(), 9135, 1, &mut not_found);
    assert!(
        matches!(result, Err(FetchError::NotFound { .. })),
        "{result:?}"
    );
    assert!(!dir.path().join("9135/session.json").exists());
}
