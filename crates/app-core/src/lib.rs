// what the desktop app (app/, Tauri) asks the store for, as plain functions over &Store so they
// run and test without a window (md/APP.md). the Tauri commands in app/src-tauri only call these
//
//   library    the screens' lists: track + car rows, sessions, laps, F1 drivers; compare, import,
//              delete
//   downloads  OpenF1 drivers fetched and bulk loaded in the background, with progress
//   edges      the real track on the map: track-edges builds on a thread, stored in the database
//   error      one error type the UI can show
pub mod downloads;
pub mod edges;
pub mod error;
pub mod library;

pub use error::AppError;
