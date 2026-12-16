// one error for the app: a sentence the UI can show as it is. every library error turns into one
use lsm_kv::store::StoreError;
use racedata::compare::CompareError;
use racedata::delete::DeleteError;
use racedata::ibt::IbtError;
use racedata::import::ImportError;
use racedata::openf1::fetch::FetchError;
use racedata::openf1::import::F1ImportError;
use racedata::read::ReadError;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppError {
    pub message: String,
}

impl AppError {
    pub fn new(message: impl Into<String>) -> AppError {
        AppError {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> AppError {
        AppError::new(format!("the database failed: {error:?}"))
    }
}

impl From<ReadError> for AppError {
    fn from(error: ReadError) -> AppError {
        match error {
            ReadError::SessionNotFound => AppError::new("that session isn't in the database"),
            ReadError::LapNotFound(lap) => AppError::new(format!("the session has no lap {lap}")),
            other => AppError::new(format!("reading the lap failed: {other:?}")),
        }
    }
}

impl From<CompareError> for AppError {
    fn from(error: CompareError) -> AppError {
        match error {
            CompareError::SameLap => AppError::new("pick two different laps"),
            CompareError::TooFewRows => AppError::new("one of the laps has too little data"),
            other => AppError::new(format!("comparing failed: {other:?}")),
        }
    }
}

impl From<DeleteError> for AppError {
    fn from(error: DeleteError) -> AppError {
        match error {
            DeleteError::NotFound => AppError::new("that session isn't in the database"),
            DeleteError::Store(error) => error.into(),
        }
    }
}

impl From<ImportError> for AppError {
    fn from(error: ImportError) -> AppError {
        match error {
            ImportError::AlreadyImported => AppError::new("this session is already imported"),
            ImportError::NoLaps => AppError::new("the file has no laps on track"),
            ImportError::Ibt(error) => {
                AppError::new(format!("not a readable .ibt file: {error:?}"))
            }
            other => AppError::new(format!("the import failed: {other:?}")),
        }
    }
}

impl From<IbtError> for AppError {
    fn from(error: IbtError) -> AppError {
        AppError::new(format!("not a readable .ibt file: {error:?}"))
    }
}

impl From<FetchError> for AppError {
    fn from(error: FetchError) -> AppError {
        match error {
            FetchError::Http { url, message } => {
                AppError::new(format!("OpenF1 didn't answer ({message}): {url}"))
            }
            FetchError::NotFound { url } => {
                AppError::new(format!("OpenF1 has no data there (yet): {url}"))
            }
            other => AppError::new(format!("the download failed: {other:?}")),
        }
    }
}

impl From<F1ImportError> for AppError {
    fn from(error: F1ImportError) -> AppError {
        match error {
            F1ImportError::UnknownCircuit(circuit) => AppError::new(format!(
                "circuit {circuit} isn't in the track table yet (tracks/tracks.toml)"
            )),
            F1ImportError::NoLaps => AppError::new("this driver has no laps in the session"),
            F1ImportError::AlreadyImported => AppError::new("this driver is already imported"),
            other => AppError::new(format!("the F1 import failed: {other:?}")),
        }
    }
}
