// the session metadata value (key 0x07 | session | driver): which laps exist and their times, as
// TOML text. the app reads this first to pick laps (md/IMPORT.md "Session metadata (0x07)")
use serde::{Deserialize, Serialize};

// bump when a field changes meaning. decode refuses any other version
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub version: u32,
    // "iracing" (F1 sessions come later)
    pub source: String,
    pub session_id: u32,
    pub driver_id: u32,
    pub driver_name: String,
    pub track_id: u32,
    pub track_name: String,
    pub track_display_name: String,
    pub track_config: String,
    pub track_length_m: f64,
    pub car: String,
    pub car_id: u32,
    pub tick_rate: u32,
    // "f1" or "iracing": where the sector lines in the keys came from
    pub key_sector_source: String,
    pub key_sector_lines: Vec<f64>,
    // iRacing's own split points, without the 0 at the start
    pub iracing_splits: Vec<f64>,
    // a Vec of structs becomes [[laps]] blocks in TOML
    pub laps: Vec<LapMeta>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LapMeta {
    pub number: u16,
    pub complete: bool,
    pub pit_lap: bool,
    // None for incomplete laps. TOML has no "null", so the toml crate just leaves the line out,
    // and reading it back a missing line becomes None again
    pub lap_time: Option<f64>,
    pub key_sector_times: Option<Vec<f64>>,
    pub iracing_split_times: Option<Vec<f64>>,
    pub start_time: Option<f64>,
}

// why a stored value isn't readable metadata
#[derive(Debug)]
pub enum MetadataError {
    // the bytes aren't UTF-8 text
    NotUtf8,
    // text, but not TOML, or fields are missing / the wrong type
    Toml(toml::de::Error),
    // written by a newer app
    UnknownVersion(u32),
}

impl SessionMeta {
    pub fn encode(&self) -> Result<Vec<u8>, toml::ser::Error> {
        Ok(toml::to_string(self)?.into_bytes())
    }

    pub fn decode(bytes: &[u8]) -> Result<SessionMeta, MetadataError> {
        let text: &str = std::str::from_utf8(bytes).map_err(|_| MetadataError::NotUtf8)?;
        let meta: SessionMeta = toml::from_str(text).map_err(MetadataError::Toml)?;
        if meta.version != VERSION {
            return Err(MetadataError::UnknownVersion(meta.version));
        }
        Ok(meta)
    }
}

#[cfg(test)]
mod tests;
