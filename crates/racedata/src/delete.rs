// deleting a session: which key ranges make one, then one Store::drop_ranges call
// (md-notes/delete-session-decisions.md). the store drops whole files: every import is a bulk
// load, so a session's keys sit in files of their own
//
// sim: one driver's session, 3 ranges: 0x05 / 0x06 / 0x07 | session | driver
// F1: the whole session, every driver, 4 ranges: 0x01 / 0x02 / 0x03 / 0x04 | session
use lsm_kv::store::{DropInfo, Store, StoreError};

use crate::keys::{
    F1_DRIVER, F1_POSITION, F1_SESSION, F1_TELEMETRY, SIM_POSITION, SIM_SESSION, SIM_TELEMETRY,
    f1_session_key, session_key,
};

#[derive(Debug)]
pub enum DeleteError {
    // no metadata for it (0x07 for sim, 0x03 for F1): nothing to delete
    NotFound,
    Store(StoreError),
}

impl From<StoreError> for DeleteError {
    fn from(error: StoreError) -> DeleteError {
        DeleteError::Store(error)
    }
}

// [prefix, the next prefix): every key that starts with prefix.
// the end is the prefix + 1 as a big number: 05 00 00 00 07 -> 05 00 00 00 08,
// a last byte of FF carries: 05 00 00 00 FF -> 05 00 00 01 00
pub fn prefix_range(prefix: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut end: Vec<u8> = prefix.to_vec();
    for byte in end.iter_mut().rev() {
        if *byte == u8::MAX {
            *byte = 0;
        } else {
            *byte += 1;
            break;
        }
    }
    (prefix.to_vec(), end)
}

// namespace | session | driver, for 0x05, 0x06, 0x07
pub fn sim_session_ranges(session: u32, driver: u32) -> Vec<(Vec<u8>, Vec<u8>)> {
    [SIM_TELEMETRY, SIM_POSITION, SIM_SESSION]
        .iter()
        .map(|namespace| {
            let mut prefix: Vec<u8> = vec![*namespace];
            prefix.extend_from_slice(&session.to_be_bytes());
            prefix.extend_from_slice(&driver.to_be_bytes());
            prefix_range(&prefix)
        })
        .collect()
}

// namespace | session, for 0x01, 0x02, 0x03, 0x04: every driver of the session
pub fn f1_session_ranges(session: u32) -> Vec<(Vec<u8>, Vec<u8>)> {
    [F1_TELEMETRY, F1_POSITION, F1_SESSION, F1_DRIVER]
        .iter()
        .map(|namespace| {
            let mut prefix: Vec<u8> = vec![*namespace];
            prefix.extend_from_slice(&session.to_be_bytes());
            prefix_range(&prefix)
        })
        .collect()
}

// one sim session of one driver: every lap, the position, the metadata
pub fn delete_sim_session(
    store: &Store,
    session: u32,
    driver: u32,
) -> Result<DropInfo, DeleteError> {
    if store.get(&session_key(session, driver))?.is_none() {
        return Err(DeleteError::NotFound);
    }
    Ok(store.drop_ranges(&sim_session_ranges(session, driver))?)
}

// a whole F1 session: every driver imported from it, and the session itself (0x03)
pub fn delete_f1_session(store: &Store, session: u32) -> Result<DropInfo, DeleteError> {
    if store.get(&f1_session_key(session))?.is_none() {
        return Err(DeleteError::NotFound);
    }
    Ok(store.drop_ranges(&f1_session_ranges(session))?)
}

#[cfg(test)]
mod tests;
