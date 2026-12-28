// LSM-KV, the desktop app. each command hands one call to crates/app-core (tested there, in
// Docker) and sends the result to the UI as JSON. the slow ones are `async`: they run off the
// window's thread, so it keeps drawing
//
// where the data lives: the app's data folder (~/Library/Application Support/app.lsm-kv on a
// Mac), store/, tile-cache/ and openf1/ in it. for development, LSM_KV_STORE,
// LSM_KV_TILE_CACHE and LSM_KV_OPENF1 point somewhere else (md/APP.md)
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::Arc;

use app_core::AppError;
use app_core::downloads::{self, Download, Downloads, F1Driver, F1Session};
use app_core::edges::{self, Build, EdgeBuilds, EdgesView, StoreEdges, UreqHttp};
use app_core::library::{self, Deleted, F1Stored, Imported, LapRow, SessionRow, TrackCar};
use lsm_kv::config::Config;
use lsm_kv::store::Store;
use racedata::compare::{Comparison, LapKey};
use racedata::openf1::fetch::http_get;
use tauri::{Manager, State};

struct AppState {
    store: Arc<Store>,
    // OpenF1's files, kept after a download (a second import doesn't download again)
    openf1_root: PathBuf,
    downloads: Downloads,
    // track edges: built on threads, stored in the store, tiles + OSM in their own cache store
    edge_builds: EdgeBuilds,
}

#[tauri::command(async)]
fn home(state: State<'_, AppState>) -> Result<Vec<TrackCar>, AppError> {
    library::home(&state.store)
}

#[tauri::command(async)]
fn sessions(
    state: State<'_, AppState>,
    track_id: u32,
    car: String,
) -> Result<Vec<SessionRow>, AppError> {
    library::sessions(&state.store, track_id, &car)
}

#[tauri::command(async)]
fn sim_laps(
    state: State<'_, AppState>,
    session: u32,
    driver: u32,
) -> Result<Vec<LapRow>, AppError> {
    library::sim_laps(&state.store, session, driver)
}

#[tauri::command(async)]
fn f1_laps(state: State<'_, AppState>, session: u32, driver: u16) -> Result<Vec<LapRow>, AppError> {
    library::f1_laps(&state.store, session, driver)
}

#[tauri::command]
fn circuit_for_track(track_id: u32) -> Option<u32> {
    library::circuit_for_track(track_id)
}

#[tauri::command(async)]
fn f1_stored(state: State<'_, AppState>, circuit: Option<u32>) -> Result<Vec<F1Stored>, AppError> {
    library::f1_stored(&state.store, circuit)
}

// asks OpenF1
#[tauri::command(async)]
fn f1_sessions(circuit: u32) -> Result<Vec<F1Session>, AppError> {
    // OpenF1 lists weekends still to come: only the ones started by now
    let now_us: i64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(i64::MAX, |d| d.as_micros() as i64);
    downloads::f1_sessions(circuit, now_us, &mut http_get)
}

// asks OpenF1
#[tauri::command(async)]
fn f1_drivers(session: u32) -> Result<Vec<F1Driver>, AppError> {
    downloads::f1_drivers(session, &mut http_get)
}

// starts a driver's download + import on a thread of its own, answers straight away
#[tauri::command]
fn start_download(state: State<'_, AppState>, session: u32, driver: u16) -> Vec<Download> {
    state.downloads.start(
        state.store.clone(),
        state.openf1_root.clone(),
        session,
        driver,
        Box::new(http_get),
    );
    state.downloads.list()
}

#[tauri::command]
fn downloads(state: State<'_, AppState>) -> Vec<Download> {
    state.downloads.list()
}

#[tauri::command(async)]
fn compare(
    state: State<'_, AppState>,
    target: LapKey,
    comparison: LapKey,
) -> Result<Comparison, AppError> {
    library::compare_laps(&state.store, &target, &comparison)
}

// the track's edges are built next, on a thread, if it has none yet
#[tauri::command(async)]
fn import_ibt(state: State<'_, AppState>, path: PathBuf) -> Result<Imported, AppError> {
    let imported: Imported = library::import_ibt(&state.store, &path)?;
    // a failed start doesn't fail the import: the map shows the band and tries again later
    let _ = state.edge_builds.ensure(imported.track_id);
    Ok(imported)
}

// the map's track edges for a comparison, on its frame (origin: the comparison's map_origin).
// starts the track's build if it has none yet
#[tauri::command(async)]
fn map_edges(
    state: State<'_, AppState>,
    target: LapKey,
    comparison: LapKey,
    origin: Option<[f64; 2]>,
) -> Result<EdgesView, AppError> {
    edges::for_comparison(&state.edge_builds, &target, &comparison, origin)
}

#[tauri::command]
fn edge_builds(state: State<'_, AppState>) -> Vec<Build> {
    state.edge_builds.list()
}

#[tauri::command(async)]
fn delete_sim(state: State<'_, AppState>, session: u32, driver: u32) -> Result<Deleted, AppError> {
    library::delete_sim(&state.store, session, driver)
}

// the env var if it's set, else the folder in the app's data folder
fn folder(variable: &str, data: &std::path::Path, name: &str) -> PathBuf {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| data.join(name))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data: PathBuf = app.path().app_data_dir()?;
            let store_dir: PathBuf = folder("LSM_KV_STORE", &data, "store");
            let openf1_root: PathBuf = folder("LSM_KV_OPENF1", &data, "openf1");
            let cache_dir: PathBuf = folder("LSM_KV_TILE_CACHE", &data, "tile-cache");
            std::fs::create_dir_all(&store_dir)?;
            let store: Arc<Store> =
                Arc::new(Store::open(&store_dir, Config::default()).map_err(|error| {
                    format!("can't open the database at {store_dir:?}: {error:?}")
                })?);
            // only a cache: deleting the folder costs a download, nothing else
            let cache: Arc<Store> =
                Arc::new(Store::open(&cache_dir, Config::default()).map_err(|error| {
                    format!("can't open the tile cache at {cache_dir:?}: {error:?}")
                })?);
            let edge_builds: EdgeBuilds = EdgeBuilds::new(
                Arc::new(StoreEdges {
                    main: store.clone(),
                    cache,
                }),
                Arc::new(UreqHttp::new()),
                track_edges::Options::default(),
            );
            app.manage(AppState {
                store,
                openf1_root,
                downloads: Downloads::new(),
                edge_builds,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            home,
            sessions,
            sim_laps,
            f1_laps,
            circuit_for_track,
            f1_stored,
            f1_sessions,
            f1_drivers,
            start_download,
            downloads,
            compare,
            import_ibt,
            map_edges,
            edge_builds,
            delete_sim,
        ])
        .run(tauri::generate_context!())
        .expect("the app failed to start");
}
