# .ibt import

**Status:** Done Dec 2 (branch `ibt-import`): 56 tests, all 4 real files import. ROADMAP milestone 1, step 2 (second half).

## What it is

- `racedata::import::import_ibt(store, path)`: one iRacing `.ibt` file into the store, all or nothing
- Only the user's own car (IBT.md). Every lap, with what's known about it in the session metadata

```
.ibt -> laps + sector times (src/ibt, done) -> each lap cut into chunks at the key sector lines (<= 512 rows)
     -> 0x05 telemetry keys + 0x06 position keys + one 0x07 session metadata value
     -> one bulk load (BULK_LOAD.md): one seq, all or nothing
```

## Decisions (Nov 22)

| # | Decision | Choice | Rejected |
|---|---|---|---|
| I1 | Which laps | Every lap: complete, incomplete (out lap, in lap, resets), pit laps. The metadata says which | Complete laps only: out laps and laps with a reset would be gone for good |
| I2 | Telemetry channels | The v1 screen's (PRODUCT.md) + DRS when the file has it | g-forces, brake bias: car response and setup, not what the driver did. Left out to avoid scope creep |
| I3 | Raw or processed pedals | Both, see the trade-off below | Raw only: loses auto rev-matching, ABS, auto-clutch. Processed squeezed into 1 byte (+5%): a scaling rule in the catalog for a small saving |
| I4 | Clutch direction | 0 = released, 1 = pressed, like throttle and brake. iRacing's `Clutch` is the other way round (1 = engaged = pedal up), stored as `1 - Clutch`. Still a full 0..1 scale: a bite point shows | iRacing's direction as is: every reader would have to flip it |
| I5 | Session metadata format | TOML with a `version` field. `serde` and `toml` are already dependencies, readable when debugging, ~5-10 KB for a 60 lap stint | JSON (a new dependency, the Rust backend reads the store anyway). Custom binary (most code, versioning by hand) |
| I6 | Driver name | The user's own display name is stored, so a friend who imports the session sees a name, not a customer id. It only leaves the PC in an export | Customer id only |
| I7 | Who writes it | The user, from a step-by-step guide | |

### Trade-off: raw and processed pedals (I3), accepted Nov 22

- Raw = the driver's feet (`ThrottleRaw`, `BrakeRaw`, `ClutchRaw`). Processed = what the car got (`Throttle`, `Brake`, `Clutch`)
- They differ in ways only the processed channels show. Measured on the 3 real files, on-track rows, difference > 0.05:

| Channel | Rows that differ | What it is |
|---|---|---|
| Throttle | 0.3-2% | Auto rev-matching: 0.75 throttle with the pedal at 0.00, at 167 km/h |
| Brake | 1% (W13), ~10% (GT3s) | ABS (the W13 has none) |
| Clutch | 8-13% | Auto-clutch working while the pedal stays up |

- Cost: 3 more f32 columns, 12 bytes on a 62 byte row (telemetry + position): **+19% storage**

| | Raw only | Raw + processed | Extra |
|---|---|---|---|
| One lap (~7,500 rows) | ~465 KB | ~555 KB | +90 KB |
| One hour of driving | ~13.4 MB | ~16.0 MB | +2.6 MB |
| 100 hours of driving | ~1.3 GB | ~1.6 GB | +260 MB |

- Accepted: 19% is a big percentage, but +260 MB per 100 hours of driving is small for a desktop app. Lap loads stay in milliseconds
- In the 3 files the raw clutch is never part pressed on track (0 rows between 0.05 and 0.95): no standing starts, or the auto-clutch did them. A race start worked by hand would show in the raw channel

## Channels

New catalog ids (CHUNK.md): 11 `clutch`, 12 `throttle_car`, 13 `brake_car`, 14 `clutch_car`. Ids 5 / 6 (`throttle`, `brake`) are the driver's pedal.

| Stream | Column (id) | iRacing channel | Stored as |
|---|---|---|---|
| 0x05 telemetry | time (1) | `SessionTime` | u32, us since the chunk's first row |
| | lap_dist (2) | `LapDist` | f32, m |
| | lap_dist_pct (3) | `LapDistPct` | f32, 0..1 |
| | speed (4) | `Speed` | f32, m/s |
| | throttle (5) | `ThrottleRaw` | f32, 0 released .. 1 pressed |
| | brake (6) | `BrakeRaw` | f32, 0 .. 1 |
| | clutch (11) | `1 - ClutchRaw` | f32, 0 .. 1 |
| | throttle_car (12) | `Throttle` | f32, 0 .. 1 |
| | brake_car (13) | `Brake` | f32, 0 .. 1 |
| | clutch_car (14) | `1 - Clutch` | f32, 0 .. 1 |
| | steering (7) | `SteeringWheelAngle` | f32, rad |
| | gear (8) | `Gear` | i8 |
| | rpm (9) | `RPM` | f32 |
| | drs (10) | `DRS_Status`, only if the file has it | u8, iRacing's value |
| 0x06 position | time (1) | `SessionTime` | u32 |
| | lat (20), lon (21) | `Lat`, `Lon` | f64, degrees |
| | alt (22) | `Alt` | f32, m |

- A missing required channel is an error (`IbtError::MissingChannel`), DRS is the only optional one

## Cutting a lap into chunks

- Rows come from `split_laps` (glitch rows and off-track rows already dropped)
- Each row's sector: `SectorLines::sector_of(LapDistPct)` on the key sector lines (TRACKS.md), **never going backwards inside a lap**: iRacing's lap fraction wobbles back by up to 0.005, which near a line would flip the sector back and break key order. A row's sector is the highest seen so far in its lap
- A new chunk starts when: the sector changes, the chunk has 512 rows (`chunk::max_rows`), or rows aren't consecutive (a gap: off track, a reset)
- Chunk numbers count from 0 inside each (lap, sector)
- Telemetry and position are cut at the same rows: chunk n of 0x05 and chunk n of 0x06 cover the same samples
- `start_us` = `SessionTime` of the first row in us, the time column = offsets from it

## Keys

DESIGN.md section 6. Built in `racedata::keys`, big endian:

| Namespace | Key | Length |
|---|---|---|
| 0x05 telemetry | `05 \| session u32 \| driver u32 \| lap u16 \| sector u8 \| chunk u16` | 14 B |
| 0x06 position | same with `06` | 14 B |
| 0x07 session metadata | `07 \| session u32 \| driver u32` | 9 B |

- session = session start from the `.ibt` header, Unix seconds. driver = iRacing customer id
- Keys come out sorted without sorting: laps ascending (split_laps), sectors never going backwards, chunks counting up. The ingest gets every 0x05 key, then every 0x06 key, then the 0x07 key
- `keys::lap_range(namespace, session, driver, lap) -> (start, end)`: the scan range of one lap (SCAN.md: the app scans a lap at a time)

## Session metadata (0x07)

```toml
version = 1
source = "iracing"
session_id = 1794869519
driver_id = 123456
driver_name = "..."
track_id = 523
track_name = "spa 2024 up"
track_display_name = "Circuit de Spa-Francorchamps"
track_config = "Grand Prix"
track_length_m = 6929.3
car = "Mercedes-AMG W13 E Performance"
car_id = 123
tick_rate = 60
key_sector_source = "f1"          # or "iracing"
key_sector_lines = [0.3231, 0.7244]
iracing_splits = [0.313076, 0.522864, 0.723114]

[[laps]]
number = 2
complete = true
pit_lap = false
lap_time = 124.773                 # complete laps only
key_sector_times = [35.221, 57.923, 31.629]
iracing_split_times = [34.366, 30.042, 28.571, 31.794]
start_time = 152.317               # session seconds at the line
```

- `version`: bumped when a field changes meaning. A reader refuses a version it doesn't know
- Incomplete laps have no lap or sector times (TOML leaves the fields out)
- `start_time`: session seconds when the lap crossed the line. There whenever the lap started at the line, also on an incomplete lap. The reader turns sample times into seconds since it (added Dec 2, still version 1: optional, older values decode with none)
- The app's first read when opening a comparison: which laps exist, which is fastest (SCAN.md)

## Errors

| `ImportError` | When |
|---|---|
| `Ibt(IbtError)` | The file can't be read, or a required channel / session field is missing |
| `Chunk(ChunkError)` | A chunk failed its checks (a bug: the import builds them) |
| `Metadata(toml::ser::Error)` | The metadata failed to serialize (a bug) |
| `AlreadyImported` | The store refused the ingest with `IngestError::Overlaps`: this session is already there |
| `Store(StoreError)` | Any other store error |
| `NoLaps` | The file has no rows on track |

## Tests

Synthetic files come from `src/ibt/test_file.rs` (any channels, every value a known function of the row). Each test file was checked to fail when the rule it guards is broken (`scripts/mutation-check.sh`).

| File | Tests | Proves |
|---|---|---|
| `keys/tests.rs` | 7 | Key bytes match DESIGN.md's example, big endian sort order, `lap_range` holds one lap and nothing else, lap 65535 doesn't overflow |
| `import/cut/tests.rs` | 10 | 1,300 rows in one sector cut 512 / 512 / 276, chunks restart at 0 in each sector, a wobble back across a line stays in the later sector, a row gap starts a new chunk |
| `import/columns/tests.rs` | 13 | Every channel from its own column, clutch flipped (I4), times rounded to us, gear i8, lat / lon exact f64, DRS only when present, a full piece fits one chunk, `telemetry_types` matches `telemetry_chunk` |
| `import/metadata/tests.rs` | 10 | TOML round trip, incomplete laps have no time lines, IMPORT.md's example decodes, unknown version / not text / missing fields refused, 100 laps under 64 KiB |
| `import/tests.rs` | 16 | End to end on a synthetic session: keys in order (0x05, 0x06, 0x07), a lap scans back with every row and value, metadata times only for complete laps, a lap with a gap gets no times, nobody else from the session info stored, same file twice is `AlreadyImported` with nothing changed, a missing channel or no laps stores nothing, survives a reopen, every real file in `data/` imports |

## Measured on the real files

`cargo run -p racedata --example import -- <store dir> crates/racedata/data/*.ibt`

| File | Laps (complete) | Chunks | Stored | Fastest lap |
|---|---|---|---|---|
| BMW M4 GT3, Red Bull Ring | 5 (3) | 124 | 2.0 MB | 92.202 s, 12 chunks |
| Ferrari 499P, Daytona | 1 (0) | 2 | 29 KB | none |
| Ford Mustang GT3, Spa | 5 (3) | 170 | 2.8 MB | 139.161 s, 18 chunks |
| Mercedes W13, Spa | 4 (2) | 126 | 2.0 MB | 124.773 s, 16 chunks |

- About 0.4-0.6 MB per lap (a full lap, both pedal sets, I3)
- Only the W13 has `DRS_Status`. Every other channel is in every file
- No `skip_serializing_if` needed on the metadata: the `toml` crate leaves `None` fields out on its own

## Open questions

- Re-importing a session (new channels, a fixed bug) needs session delete first, which doesn't exist yet
- OpenF1's throttle is engine power used: closer to `throttle_car` than to the pedal. Which id it goes in is decided with the OpenF1 fetch (step 4)
- Two `.ibt` files of the same session (leaving and rejoining): same start time or not? Check before it collides (IBT.md)

## See also

[IBT.md](IBT.md) · [CHUNK.md](CHUNK.md) · [TRACKS.md](TRACKS.md) · [BULK_LOAD.md](BULK_LOAD.md) · [SCAN.md](SCAN.md) · [READ.md](READ.md) · [DESIGN.md](DESIGN.md)
