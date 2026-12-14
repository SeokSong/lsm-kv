# Reading laps back

**Status:** sim laps done Dec 2 (branch `lap-read`). F1 laps and the common JSON layout done Dec 14 (branch `f1-compare`): `crates/racedata/src/read.rs` (24 tests), `crates/racedata/src/json.rs` (12 tests).

## What it is

- The way out of the store for everything the import wrote ([IMPORT.md](IMPORT.md))
- Used by the export tool now, by the app's backend later

| Function | Reads | Gives |
|---|---|---|
| `list_sessions(store)` | every 0x07 key (one scan) | every session's metadata: the lap picker's list |
| `read_session(store, session, driver)` | one 0x07 key (get) | that session's metadata, or `SessionNotFound` |
| `read_lap(store, session, driver, lap)` | the metadata, then one lap of 0x05 and of 0x06 (two scans) | `LapData`, or `LapNotFound` |
| `list_f1(store)` | every 0x04 key (one scan), and each one's 0x03 (get) | every F1 driver with his session (`F1Entry { session, driver }`) |
| `read_f1_driver(store, session, driver)` | one 0x04 key (get) | that driver's metadata, or `SessionNotFound` |
| `read_f1_lap(store, session, driver, lap)` | the 0x04 metadata, then one lap of 0x01 and of 0x02 (two scans) | `LapData`, or `LapNotFound` |

## LapData

| Field | What |
|---|---|
| `lap` | the lap's metadata entry: number, complete, lap and sector times, start time |
| `start_time` | session seconds the times count from: the line crossing, or the first row if the lap started mid-lap |
| `time` | a value per row, seconds since `start_time` |
| `channels` | every telemetry column but time, as `Series { name, values }` named from the catalog ("speed", "throttle_car", ...) |
| `position_time` | a value per position row, seconds since `start_time`. Sim: the same as `time` (one row feeds both streams). F1: its own moments (OpenF1 samples position at other times than car data) |
| `position` | sim: lat, lon, alt. F1: x, y, z (OpenF1's units) |

- Every value is f64, whatever the column type (gear, DRS included): one shape for the lap math
- Clutch comes back as stored: 0 released .. 1 pressed
- By name, not typed fields: an F1 lap has fewer channels (no steering, no clutch) and fits the same struct
- A column id this version doesn't know comes back as `id_<n>`

## Checks

- `Uneven`: a channel with fewer values than rows (a chunk missing a column), or (sim only) position rows that aren't the telemetry rows. Refused instead of handing back data one row off. F1 has no row check between the streams: they're sampled at different moments
- Chunks are joined in key order, which is time order (sector, then chunk number)

## Lap start vs the first row

- `start_time` is iRacing's timing line. The lap fraction wraps ~0.4-0.8 m later ([IBT.md](IBT.md)), so a lap's rows start ~0.03 s after `start_time` and end a few ms after `start_time + lap_time` (measured on the W13)
- The lap math should stretch a lap to 0 m and its full length from the samples, not from `lap_time`

## Export for the prototype

- `cargo run -p racedata --example export -- <store dir>`: every sim session and F1 driver, with their complete laps
- `cargo run -p racedata --example export -- <store dir> sim <session id> <lap>`: writes `prototype/data/sim-<session>-lap<n>.json`
- `cargo run -p racedata --example export -- <store dir> f1 <session key> <driver number> <lap>`: writes `prototype/data/f1-<session>-<driver>-lap<n>.json`
- The JSON is built by `racedata::json` (`sim_json`, `f1_json`), the same layout for both sources:

| Key | What |
|---|---|
| `format` | 1. bump when the layout changes |
| `source` | `"iracing"` or `"openf1"` |
| `label` | driver and lap: `"Max VERSTAPPEN, lap 21"` |
| `track_name`, `track_length_m`, `key_sector_lines` | sim: iRacing's track and length. F1: the track table's |
| `lap` | the lap's `LapMeta` |
| `start_time`, `time`, `channels` | as in `LapData`, channels as `{ name: values }` |
| `position_time`, `position` | as in `LapData` |
| `meta` | the stored metadata as is. sim: the session (0x07). F1: `{ session (0x03), driver (0x04) }` |

- ~1.8 MB for a 125 s sim lap, ~60 KB for an F1 lap
- `prototype/data/` is git ignored: the files hold the driver's name
- The prototype that reads them: [prototype/README.md](../prototype/README.md)

## See also

[IMPORT.md](IMPORT.md) · [SCAN.md](SCAN.md) · [CHUNK.md](CHUNK.md) · [PRODUCT.md](PRODUCT.md)
