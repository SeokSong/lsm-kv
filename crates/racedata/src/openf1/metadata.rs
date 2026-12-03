// the F1 metadata values (md/OPENF1.md "Keys"): 0x03 the session, 0x04 one driver and his laps.
// TOML with a version, like the sim's 0x07 (import/metadata.rs). the laps reuse its LapMeta
use serde::{Deserialize, Serialize};

use crate::import::metadata::{LapMeta, MetadataError};
use crate::openf1::laps::{F1Lap, SectorCut};
use crate::openf1::types::CachedSession;
use crate::track::Track;

// bump when a field changes meaning. decode refuses any other version
pub const VERSION: u32 = 1;

// 0x03 | session: written once, by the first driver imported from the session
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct F1SessionMeta {
    pub version: u32,
    pub source: String, // "openf1"
    pub session_key: u32,
    pub session_name: String, // "Qualifying"
    pub session_type: String,
    pub date_start: String, // the times in the chunks count from here (D2)
    pub year: i32,
    pub circuit_key: u32,
    pub circuit_short_name: String,
    // from the track table: what the keys' sectors mean, and the length lap_dist is scaled to
    pub track_name: String,
    pub key_sector_lines: Vec<f64>,
    pub lap_length_m: f64,
}

// 0x04 | session | driver
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct F1DriverMeta {
    pub version: u32,
    pub source: String,
    pub session_key: u32,
    pub driver_number: u16,
    pub full_name: String,
    pub name_acronym: String,
    pub team_name: Option<String>,
    // "lines" or "official": where this driver's chunks were split into sectors
    pub sector_cut: String,
    pub laps: Vec<LapMeta>,
}

// the name written in sector_cut
pub fn cut_name(cut: SectorCut) -> &'static str {
    match cut {
        SectorCut::Lines => "lines",
        SectorCut::Official => "official",
    }
}

impl F1SessionMeta {
    pub fn new(session: &CachedSession, track: &Track, lap_length_m: f64) -> F1SessionMeta {
        let info = &session.session;
        F1SessionMeta {
            version: VERSION,
            source: "openf1".to_string(),
            session_key: info.session_key,
            session_name: info.session_name.clone(),
            session_type: info.session_type.clone(),
            date_start: info.date_start.clone(),
            year: info.year,
            circuit_key: info.circuit_key,
            circuit_short_name: info.circuit_short_name.clone(),
            track_name: track.name.clone(),
            key_sector_lines: track.f1_sector_lines.clone(),
            lap_length_m,
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, toml::ser::Error> {
        Ok(toml::to_string(self)?.into_bytes())
    }

    pub fn decode(bytes: &[u8]) -> Result<F1SessionMeta, MetadataError> {
        let text: &str = std::str::from_utf8(bytes).map_err(|_| MetadataError::NotUtf8)?;
        let meta: F1SessionMeta = toml::from_str(text).map_err(MetadataError::Toml)?;
        if meta.version != VERSION {
            return Err(MetadataError::UnknownVersion(meta.version));
        }
        Ok(meta)
    }
}

impl F1DriverMeta {
    pub fn new(session: &CachedSession, laps: &[F1Lap], cut: SectorCut) -> F1DriverMeta {
        let driver = &session.driver;
        F1DriverMeta {
            version: VERSION,
            source: "openf1".to_string(),
            session_key: session.session.session_key,
            driver_number: driver.driver_number,
            full_name: driver.full_name.clone(),
            name_acronym: driver.name_acronym.clone(),
            team_name: driver.team_name.clone(),
            sector_cut: cut_name(cut).to_string(),
            laps: laps
                .iter()
                .map(|lap| LapMeta {
                    number: lap.number,
                    complete: lap.complete,
                    pit_lap: lap.pit_out,
                    lap_time: lap.lap_time,
                    // always F1's own timing, whichever cut split the chunks. like sim: an
                    // incomplete lap has no times
                    key_sector_times: if lap.complete {
                        lap.sector_times.clone()
                    } else {
                        None
                    },
                    iracing_split_times: None,
                    start_time: Some((lap.start_us - session.start_us) as f64 / 1e6),
                })
                .collect(),
        }
    }

    pub fn encode(&self) -> Result<Vec<u8>, toml::ser::Error> {
        Ok(toml::to_string(self)?.into_bytes())
    }

    pub fn decode(bytes: &[u8]) -> Result<F1DriverMeta, MetadataError> {
        let text: &str = std::str::from_utf8(bytes).map_err(|_| MetadataError::NotUtf8)?;
        let meta: F1DriverMeta = toml::from_str(text).map_err(MetadataError::Toml)?;
        if meta.version != VERSION {
            return Err(MetadataError::UnknownVersion(meta.version));
        }
        Ok(meta)
    }
}

#[cfg(test)]
mod tests;
