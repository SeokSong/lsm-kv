// imports one .ibt session into the store: every lap cut into chunks (0x05 telemetry, 0x06
// position) plus one metadata value (0x07), all in one bulk load (md/IMPORT.md)
pub mod columns;
pub mod cut;
pub mod metadata;

use std::path::Path;

use lsm_kv::store::{Ingest, IngestError, IngestInfo, Store, StoreError};

use crate::chunk::{ChunkError, max_rows};
use crate::ibt::{IbtError, IbtFile, Lap, LapChannels, SessionInfo, sector_times, split_laps};
use crate::keys::{SIM_POSITION, SIM_TELEMETRY, chunk_key, session_key};
use crate::track::{self, SectorLines, SectorSource};
use columns::{Columns, position_chunk, telemetry_chunk, telemetry_types};
use cut::cut_lap;
use metadata::{LapMeta, SessionMeta, VERSION};

#[derive(Debug, Clone, PartialEq)]
pub struct ImportSummary {
    pub session_id: u32,
    pub driver_id: u32,
    // every lap, and how many of them are complete
    pub laps: usize,
    pub complete_laps: usize,
    // telemetry + position chunks (the metadata value isn't counted)
    pub chunks: usize,
    // bytes written to SSTables (IngestInfo.bytes)
    pub bytes: u64,
}

// md/IMPORT.md "Errors"
#[derive(Debug)]
pub enum ImportError {
    // the file can't be read, or a required channel / session field is missing
    Ibt(IbtError),
    // a chunk failed its checks (a bug: the import builds them)
    Chunk(ChunkError),
    // the metadata failed to serialize (a bug)
    Metadata(toml::ser::Error),
    // the store already has this session
    AlreadyImported,
    // any other store error
    Store(StoreError),
    // the file has no rows on track
    NoLaps,
}

// these let `?` turn each error into an ImportError (like From<IngestError> for StoreError)
impl From<IbtError> for ImportError {
    fn from(error: IbtError) -> ImportError {
        ImportError::Ibt(error)
    }
}

impl From<ChunkError> for ImportError {
    fn from(error: ChunkError) -> ImportError {
        ImportError::Chunk(error)
    }
}

impl From<toml::ser::Error> for ImportError {
    fn from(error: toml::ser::Error) -> ImportError {
        ImportError::Metadata(error)
    }
}

impl From<StoreError> for ImportError {
    fn from(error: StoreError) -> ImportError {
        match error {
            StoreError::Ingest(IngestError::Overlaps) => ImportError::AlreadyImported,
            other => ImportError::Store(other),
        }
    }
}

// opens the file, then import_file
pub fn import_ibt(store: &Store, path: &Path) -> Result<ImportSummary, ImportError> {
    let file = IbtFile::open(path)?;
    import_file(store, &file)
}

// the tests call this one with a synthetic file, so they don't need one on disk
pub fn import_file(store: &Store, file: &IbtFile) -> Result<ImportSummary, ImportError> {
    let info: SessionInfo = SessionInfo::read(file)?;
    let channels: LapChannels = LapChannels::read(file)?;
    let laps: Vec<Lap> = split_laps(&channels);
    if laps.is_empty() {
        return Err(ImportError::NoLaps);
    }

    let columns: Columns = Columns::read(file)?;

    let key: SectorLines = track::key_sectors(info.track_id, &info.iracing_splits);
    let rows_per_chunk: usize = max_rows(&telemetry_types(&columns));

    let mut telemetry: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut position: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();

    for lap in &laps {
        for piece in cut_lap(&lap.rows, &columns.lap_dist_pct, &key, rows_per_chunk) {
            let tele_key: Vec<u8> = chunk_key(
                SIM_TELEMETRY,
                info.session_id,
                info.driver_id,
                lap.number,
                piece.sector,
                piece.chunk,
            );
            let tele_value = telemetry_chunk(&columns, &piece)?.encode();
            telemetry.push((tele_key, tele_value));

            let pos_key: Vec<u8> = chunk_key(
                SIM_POSITION,
                info.session_id,
                info.driver_id,
                lap.number,
                piece.sector,
                piece.chunk,
            );
            let pos_value = position_chunk(&columns, &piece)?.encode();
            position.push((pos_key, pos_value));
        }
    }

    let meta: SessionMeta = session_meta(&info, &channels, &laps, &key);

    let chunk: usize = telemetry.len() + position.len();
    let mut ingest: Ingest = store.begin_ingest()?;

    for (key, value) in telemetry.into_iter().chain(position) {
        ingest.put(key, value)?;
    }
    ingest.put(session_key(info.session_id, info.driver_id), meta.encode()?)?;

    let done: IngestInfo = ingest.commit()?;

    Ok(ImportSummary {
        session_id: info.session_id,
        driver_id: info.driver_id,
        laps: laps.len(),
        complete_laps: laps.iter().filter(|lap| lap.complete).count(),
        chunks: chunk,
        bytes: done.bytes,
    })
}

// the 0x07 value: the session and every lap (md/IMPORT.md "Session metadata (0x07)")
fn session_meta(
    info: &SessionInfo,
    channels: &LapChannels,
    laps: &[Lap],
    key: &SectorLines,
) -> SessionMeta {
    // info.iracing_splits starts with 0.0 (sector 1's start). the metadata and sector_times
    // want only the lines after it
    let iracing_lines: &[f64] = &info.iracing_splits[1..];

    let lap_list: Vec<LapMeta> = laps
        .iter()
        .map(|lap| LapMeta {
            number: lap.number,
            complete: lap.complete,
            pit_lap: lap.on_pit_road,
            lap_time: if lap.complete { lap.lap_time() } else { None },
            key_sector_times: sector_times(channels, lap, &key.lines),
            iracing_split_times: sector_times(channels, lap, iracing_lines),
            start_time: lap.start_time,
        })
        .collect();

    SessionMeta {
        version: VERSION,
        source: "iracing".to_string(),
        session_id: info.session_id,
        driver_id: info.driver_id,
        driver_name: info.driver_name.clone(),
        track_id: info.track_id,
        track_name: info.track_name.clone(),
        track_display_name: info.track_display_name.clone(),
        track_config: info.track_config.clone(),
        track_length_m: info.track_length_m,
        car: info.car.clone(),
        car_id: info.car_id,
        tick_rate: info.tick_rate,
        key_sector_source: match key.source {
            SectorSource::F1 => "f1".to_string(),
            SectorSource::IRacing => "iracing".to_string(),
        },
        key_sector_lines: key.lines.clone(),
        iracing_splits: iracing_lines.to_vec(),
        laps: lap_list,
    }
}

#[cfg(test)]
mod tests;
