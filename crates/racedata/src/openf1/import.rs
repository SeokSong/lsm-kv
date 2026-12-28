// one driver's OpenF1 session from the cache folder into the store, all or nothing
// (md/OPENF1.md). like import.rs for .ibt files: chunks + metadata, one bulk load
use std::path::Path;

use lsm_kv::store::{Ingest, IngestError, IngestInfo, Store, StoreError};

use crate::chunk::{ChunkError, ColumnType, max_rows};
use crate::keys::{F1_POSITION, F1_TELEMETRY, f1_chunk_key, f1_driver_key, f1_session_key};
use crate::openf1::chunks::{position_chunk, sector_rows, split, telemetry_chunk};
use crate::openf1::laps::{F1Lap, sector_starts, split_laps};
use crate::openf1::metadata::{F1DriverMeta, F1SessionMeta};
use crate::openf1::types::{CachedSession, OpenF1Error};
use crate::track::{Track, by_openf1_circuit};

#[derive(Debug, Clone, PartialEq)]
pub struct F1ImportSummary {
    pub session_key: u32,
    pub driver_number: u16,
    pub laps: usize,
    pub complete_laps: usize,
    // telemetry + position chunks (the two metadata values aren't counted)
    pub chunks: usize,
    // false when 0x03 was already there (another driver of the session came first)
    pub wrote_session: bool,
    pub bytes: u64,
}

#[derive(Debug)]
pub enum F1ImportError {
    // the cached files: missing, broken, a bad date
    OpenF1(OpenF1Error),
    // the circuit isn't in the track table (or has no lap length): no lines to cut at
    UnknownCircuit(u32),
    // the driver has no laps in this session
    NoLaps,
    // a chunk failed its checks (a bug: the import builds them)
    Chunk(ChunkError),
    // a metadata value failed to serialize (a bug)
    Metadata(toml::ser::Error),
    // this driver's session is already in the store
    AlreadyImported,
    Store(StoreError),
}

impl From<OpenF1Error> for F1ImportError {
    fn from(error: OpenF1Error) -> F1ImportError {
        F1ImportError::OpenF1(error)
    }
}

impl From<ChunkError> for F1ImportError {
    fn from(error: ChunkError) -> F1ImportError {
        F1ImportError::Chunk(error)
    }
}

impl From<toml::ser::Error> for F1ImportError {
    fn from(error: toml::ser::Error) -> F1ImportError {
        F1ImportError::Metadata(error)
    }
}

impl From<StoreError> for F1ImportError {
    fn from(error: StoreError) -> F1ImportError {
        match error {
            StoreError::Ingest(IngestError::Overlaps) => F1ImportError::AlreadyImported,
            other => F1ImportError::Store(other),
        }
    }
}

// the telemetry chunk's column types (chunks.rs): how many rows fit in one chunk
const TELEMETRY_TYPES: [ColumnType; 9] = [
    ColumnType::U32, // time
    ColumnType::F32, // lap_dist
    ColumnType::F32, // lap_dist_pct
    ColumnType::F32, // speed
    ColumnType::F32, // throttle
    ColumnType::F32, // brake
    ColumnType::I8,  // gear
    ColumnType::F32, // rpm
    ColumnType::U8,  // drs
];

// one driver's chunks, cut and encoded as the import does it, with the laps they came from
pub struct F1Chunks {
    pub cached: CachedSession,
    pub track: Track,
    pub lap_length_m: f64,
    pub laps: Vec<F1Lap>,
    // (key, value) in key order: every telemetry chunk (0x01), then every position chunk (0x02)
    pub chunks: Vec<(Vec<u8>, Vec<u8>)>,
}

pub fn import_openf1(
    store: &Store,
    root: &Path,
    session: u32,
    driver: u16,
) -> Result<F1ImportSummary, F1ImportError> {
    let F1Chunks {
        cached,
        track,
        lap_length_m: length,
        laps,
        chunks: records,
    } = openf1_chunks(root, session, driver)?;

    // every driver of a session shares 0x03: written again, the bulk load would fail as an overlap
    let wrote_session: bool = store.get(&f1_session_key(session))?.is_none();

    // in key order: 0x01, 0x02, 0x03 (only if new), 0x04
    let chunks: usize = records.len();
    let mut ingest: Ingest = store.begin_ingest()?;
    for (key, value) in records {
        ingest.put(key, value)?;
    }
    if wrote_session {
        let meta: F1SessionMeta = F1SessionMeta::new(&cached, &track, length);
        ingest.put(f1_session_key(session), meta.encode()?)?;
    }
    let meta: F1DriverMeta = F1DriverMeta::new(&cached, &laps);
    ingest.put(f1_driver_key(session, driver), meta.encode()?)?;
    let done: IngestInfo = ingest.commit()?;

    Ok(F1ImportSummary {
        session_key: session,
        driver_number: driver,
        laps: laps.len(),
        complete_laps: laps.iter().filter(|lap| lap.complete).count(),
        chunks,
        wrote_session,
        bytes: done.bytes,
    })
}

// the cached files cut into sector chunks, nothing written. the import and the write
// amplification benchmark (examples/write_amp.rs) both start here
pub fn openf1_chunks(root: &Path, session: u32, driver: u16) -> Result<F1Chunks, F1ImportError> {
    let cached: CachedSession = CachedSession::load(root, session, driver)?;
    // the lines to cut at and the length to scale to come from the track table: no guessing
    let circuit: u32 = cached.session.circuit_key;
    let track: Track = by_openf1_circuit(circuit).ok_or(F1ImportError::UnknownCircuit(circuit))?;
    let length: f64 = track
        .f1_lap_length_m
        .ok_or(F1ImportError::UnknownCircuit(circuit))?;
    let laps: Vec<F1Lap> = split_laps(&cached);
    if laps.is_empty() {
        return Err(F1ImportError::NoLaps);
    }

    // every chunk as (key, value): all telemetry keys sort before all position keys
    let rows_per_chunk: usize = max_rows(&TELEMETRY_TYPES);
    let mut telemetry: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut position: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for lap in &laps {
        let starts: Vec<i64> = sector_starts(lap, &cached.car_us, &track.f1_sector_lines);
        for sector in 1..=(track.f1_sector_lines.len() as u8 + 1) {
            let car_rows = sector_rows(&cached.car_us, lap.car_rows.clone(), &starts, sector);
            for (n, rows) in split(car_rows, rows_per_chunk).into_iter().enumerate() {
                let key: Vec<u8> =
                    f1_chunk_key(F1_TELEMETRY, session, driver, lap.number, sector, n as u16);
                telemetry.push((key, telemetry_chunk(&cached, lap, rows, length)?.encode()));
            }
            let location_rows = sector_rows(
                &cached.location_us,
                lap.location_rows.clone(),
                &starts,
                sector,
            );
            for (n, rows) in split(location_rows, rows_per_chunk).into_iter().enumerate() {
                let key: Vec<u8> =
                    f1_chunk_key(F1_POSITION, session, driver, lap.number, sector, n as u16);
                position.push((key, position_chunk(&cached, rows)?.encode()));
            }
        }
    }

    telemetry.extend(position);
    Ok(F1Chunks {
        cached,
        track,
        lap_length_m: length,
        laps,
        chunks: telemetry,
    })
}

#[cfg(test)]
mod tests;
