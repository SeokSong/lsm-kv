// reads what the import wrote back out of the store: the session list (0x07 metadata), and one
// lap as plain arrays (0x05 telemetry + 0x06 position chunks, joined). what the lap comparison
// and later the app's backend use (md-notes/lap-compare-decisions.md)
use lsm_kv::store::{KeyValue, Store, StoreError};

use crate::chunk::{Chunk, ChunkError, ColumnData, TIME, lookup};
use crate::import::metadata::{LapMeta, MetadataError, SessionMeta};
use crate::keys::{
    F1_DRIVER, F1_POSITION, F1_TELEMETRY, SIM_POSITION, SIM_SESSION, SIM_TELEMETRY, f1_driver_key,
    f1_lap_range, f1_session_key, lap_range, session_key,
};
use crate::openf1::metadata::{F1DriverMeta, F1SessionMeta};

// one channel of a lap: its catalog name ("speed", "lat", ...) and a value per row
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LapData {
    // the lap's entry in the session metadata: number, complete, lap and sector times
    pub lap: LapMeta,
    // session seconds the times count from: the line crossing, or the first row when the lap
    // started mid-lap (no crossing)
    pub start_time: f64,
    // a value per row: seconds since start_time
    pub time: Vec<f64>,
    // every telemetry column except time, in the order the chunks list them
    pub channels: Vec<Series>,
    // a value per position row: seconds since start_time. sim: the same as time (one row feeds both
    // streams). F1: OpenF1 samples position at other moments than the car data
    pub position_time: Vec<f64>,
    // sim: lat, lon, alt. F1: x, y, z (OpenF1's own units)
    pub position: Vec<Series>,
}

#[derive(Debug)]
pub enum ReadError {
    // no metadata for this session + driver
    SessionNotFound,
    // the session has no lap with this number
    LapNotFound(u16),
    Store(StoreError),
    Chunk(ChunkError),
    Metadata(MetadataError),
    // a channel with fewer values than rows, or telemetry and position with different rows
    Uneven,
}

impl From<StoreError> for ReadError {
    fn from(error: StoreError) -> ReadError {
        ReadError::Store(error)
    }
}

impl From<ChunkError> for ReadError {
    fn from(error: ChunkError) -> ReadError {
        ReadError::Chunk(error)
    }
}

impl From<MetadataError> for ReadError {
    fn from(error: MetadataError) -> ReadError {
        ReadError::Metadata(error)
    }
}

// every session in the store: all the 0x07 keys, decoded
pub fn list_sessions(store: &Store) -> Result<Vec<SessionMeta>, ReadError> {
    let entry: Vec<KeyValue> = store.scan(&[SIM_SESSION], &[SIM_SESSION + 1])?;
    let mut sessions: Vec<SessionMeta> = Vec::new();
    for row in entry {
        sessions.push(SessionMeta::decode(&row.value)?);
    }

    Ok(sessions)
}

pub fn read_session(store: &Store, session: u32, driver: u32) -> Result<SessionMeta, ReadError> {
    let bytes: Vec<u8> = store
        .get(&session_key(session, driver))?
        .ok_or(ReadError::SessionNotFound)?;

    Ok(SessionMeta::decode(&bytes)?)
}

pub fn read_lap(store: &Store, session: u32, driver: u32, lap: u16) -> Result<LapData, ReadError> {
    let meta: SessionMeta = read_session(store, session, driver)?;
    let lap_meta = meta
        .laps
        .iter()
        .find(|entry| entry.number == lap)
        .ok_or(ReadError::LapNotFound(lap))?
        .clone();

    let (tel_start, tel_end) = lap_range(SIM_TELEMETRY, session, driver, lap);
    let (tel_time, channels) = join(&store.scan(&tel_start, &tel_end)?)?;
    let (pos_start, pos_end) = lap_range(SIM_POSITION, session, driver, lap);
    let (pos_time, position) = join(&store.scan(&pos_start, &pos_end)?)?;

    if pos_time != tel_time {
        return Err(ReadError::Uneven);
    }

    let start_time: f64 = lap_meta.start_time.unwrap_or(tel_time[0]);
    let time: Vec<f64> = tel_time.iter().map(|t| t - start_time).collect();

    Ok(LapData {
        lap: lap_meta,
        start_time,
        position_time: time.clone(),
        time,
        channels,
        position,
    })
}

// ---------- F1 (OpenF1) ----------

// one F1 driver in the store, with his session: what an F1 lap picker lists
#[derive(Debug, Clone, PartialEq)]
pub struct F1Entry {
    pub session: F1SessionMeta,
    pub driver: F1DriverMeta,
}

// every F1 driver in the store: all the 0x04 keys, each with its session's 0x03
pub fn list_f1(store: &Store) -> Result<Vec<F1Entry>, ReadError> {
    let entries: Vec<KeyValue> = store.scan(&[F1_DRIVER], &[F1_DRIVER + 1])?;
    let mut list: Vec<F1Entry> = Vec::new();
    for entry in entries {
        let driver: F1DriverMeta = F1DriverMeta::decode(&entry.value)?;
        // every driver's session was written by the first import of that session
        let bytes: Vec<u8> = store
            .get(&f1_session_key(driver.session_key))?
            .ok_or(ReadError::SessionNotFound)?;
        let session: F1SessionMeta = F1SessionMeta::decode(&bytes)?;
        list.push(F1Entry { session, driver });
    }
    Ok(list)
}

// one F1 driver's metadata (0x04). SessionNotFound when he isn't in the store
pub fn read_f1_driver(store: &Store, session: u32, driver: u16) -> Result<F1DriverMeta, ReadError> {
    let bytes: Vec<u8> = store
        .get(&f1_driver_key(session, driver))?
        .ok_or(ReadError::SessionNotFound)?;
    Ok(F1DriverMeta::decode(&bytes)?)
}

// one F1 lap as arrays: the same LapData as sim
pub fn read_f1_lap(
    store: &Store,
    session: u32,
    driver: u16,
    lap: u16,
) -> Result<LapData, ReadError> {
    let meta: F1DriverMeta = read_f1_driver(store, session, driver)?;
    let lap_meta: LapMeta = meta
        .laps
        .iter()
        .find(|entry| entry.number == lap)
        .ok_or(ReadError::LapNotFound(lap))?
        .clone();

    let (tel_start, tel_end) = f1_lap_range(F1_TELEMETRY, session, driver, lap);
    let (tel_time, channels) = join(&store.scan(&tel_start, &tel_end)?)?;
    let (pos_start, pos_end) = f1_lap_range(F1_POSITION, session, driver, lap);
    let (pos_time, position) = join(&store.scan(&pos_start, &pos_end)?)?;

    // no pos_time == tel_time check: OpenF1 samples position at other moments than the car
    // data, so each stream keeps its own times, both counted from the lap's start
    let start_time: f64 = lap_meta.start_time.unwrap_or(tel_time[0]);
    let time: Vec<f64> = tel_time.iter().map(|t| t - start_time).collect();
    let position_time: Vec<f64> = pos_time.iter().map(|t| t - start_time).collect();

    Ok(LapData {
        lap: lap_meta,
        start_time,
        time,
        position_time,
        channels,
        position,
    })
}

// joins a stream's chunks (in key order = time order) into one time array (session seconds)
// and one Series per column
fn join(entries: &[KeyValue]) -> Result<(Vec<f64>, Vec<Series>), ReadError> {
    let mut time: Vec<f64> = Vec::new();
    let mut series: Vec<Series> = Vec::new();

    for entry in entries {
        let chunk: Chunk = Chunk::decode(&entry.value)?;

        for offset in chunk.time() {
            time.push((chunk.start_us() + *offset as u64) as f64 / 1e6);
        }
        for column in chunk.columns() {
            if column.id == TIME {
                continue;
            } else {
                let name: String = name_of(column.id);
                match series.iter_mut().find(|s| s.name == name) {
                    Some(found) => found.values.extend(to_f64(&column.data)),
                    None => series.push(Series {
                        name,
                        values: to_f64(&column.data),
                    }),
                }
            }
        }
    }

    if series.iter().any(|s| s.values.len() != time.len()) {
        return Err(ReadError::Uneven);
    }
    Ok((time, series))
}

// the catalog name of a column id, or "id_<n>" for an id this version doesn't know
fn name_of(id: u16) -> String {
    match lookup(id) {
        Some(channel) => channel.name.to_string(),
        None => format!("id_{id}"),
    }
}

// any column as f64, so every channel looks the same to the lap math
fn to_f64(data: &ColumnData) -> Vec<f64> {
    match data {
        ColumnData::U8(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::I8(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::U16(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::U32(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::I32(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::F32(values) => values.iter().map(|value| *value as f64).collect(),
        ColumnData::F64(values) => values.clone(),
    }
}

#[cfg(test)]
mod tests;
