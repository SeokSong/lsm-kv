# Reading laps back

**Status:** Done Dec 2 (branch `lap-read`): `crates/racedata/src/read.rs`, 15 tests. ROADMAP milestone 1, step 5 (first half).

## What it is

- The way out of the store for everything the import wrote ([IMPORT.md](IMPORT.md))
- Used by the export tool now, by the app's backend later

| Function | Reads | Gives |
|---|---|---|
| `list_sessions(store)` | every 0x07 key (one scan) | every session's metadata: the lap picker's list |
| `read_session(store, session, driver)` | one 0x07 key (get) | that session's metadata, or `SessionNotFound` |
| `read_lap(store, session, driver, lap)` | the metadata, then one lap of 0x05 and of 0x06 (two scans) | `LapData`, or `LapNotFound` |

## LapData

| Field | What |
|---|---|
| `lap` | the lap's metadata entry: number, complete, lap and sector times, start time |
| `start_time` | session seconds the times count from: the line crossing, or the first row if the lap started mid-lap |
| `time` | a value per row, seconds since `start_time` |
| `channels` | every telemetry column but time, as `Series { name, values }` named from the catalog ("speed", "throttle_car", ...) |
| `position` | lat, lon, alt for the same rows |

- Every value is f64, whatever the column type (gear, DRS included): one shape for the lap math
- Clutch comes back as stored: 0 released .. 1 pressed
- By name, not typed fields: an F1 lap later has fewer channels (no steering, no clutch) and fits the same struct
- A column id this version doesn't know comes back as `id_<n>`

## Checks

- `Uneven`: a channel with fewer values than rows (a chunk missing a column), or position rows that aren't the telemetry rows. Refused instead of handing back data one row off
- Chunks are joined in key order, which is time order (sector, then chunk number)

## Lap start vs the first row

- `start_time` is iRacing's timing line. The lap fraction wraps ~0.4-0.8 m later ([IBT.md](IBT.md)), so a lap's rows start ~0.03 s after `start_time` and end a few ms after `start_time + lap_time` (measured on the W13)
- The lap math should stretch a lap to 0 m and its full length from the samples, not from `lap_time`

## Export for the prototype

- `cargo run -p racedata --example export -- <store dir>`: every session and its complete laps
- `cargo run -p racedata --example export -- <store dir> <session id> <lap>`: writes `prototype/data/<session>-lap<n>.json`
- JSON: `session` (the metadata), `lap`, `start_time`, `time`, `channels` `{ name: values }`, `position` `{ lat, lon, alt }`. ~1.6 MB for a 125 s lap
- `prototype/data/` is git ignored: the files hold the driver's name
- The prototype that reads them: [prototype/README.md](../prototype/README.md)

## See also

[IMPORT.md](IMPORT.md) · [SCAN.md](SCAN.md) · [CHUNK.md](CHUNK.md) · [PRODUCT.md](PRODUCT.md)
