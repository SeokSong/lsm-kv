# iRacing .ibt files

**Status:** Rust reader done (Nov 17): `crates/racedata/src/ibt/`, 15 tests (2 on the real files). Lap times match iRacing's to 0.5 ms. Import into the store: done Dec 2 ([IMPORT.md](IMPORT.md)). Tests write synthetic files with `src/ibt/test_file.rs` (any channels, real layout).

## Where they come from

- iRacing writes one file per stint (getting in the car until getting out) to `Documents\iRacing\telemetry\` on the PC that runs the sim. Telemetry logging has to be turned on in iRacing
- No API or token: the web Data API (paused for third parties) isn't involved
- Local copies for development go in `crates/racedata/data/` (git ignored: big files, and they hold other drivers' names and ids)

## Layout (little endian)

| Part | Where | Size |
|---|---|---|
| Header: version, tick rate, session info offset / length, var count, var header offset, bytes per row, first row offset | 0 | 112 B |
| Disk sub header: session start date, start / end time, lap count, record count | 112 | 32 B |
| Var headers, one per channel: type, offset in a row, count, name, description, unit | var header offset | 144 B each |
| Session info: YAML text (track, cars, drivers, sectors) | session info offset | session info length |
| Sample rows, fixed size | first row offset | bytes per row each |

| Var type | Rust |
|---|---|
| 0 char, 1 bool | `u8`, `bool` |
| 2 int, 3 bitfield | `i32`, `u32` |
| 4 float, 5 double | `f32`, `f64` |

- Rows = (file size - first row offset) / bytes per row. The header's lap count isn't reliable (0 in files with laps): count laps from the `Lap` channel

## The 4 sample files

| File | Car | Track (TrackID) | Session | Length | Size | Drivers in session info |
|---|---|---|---|---|---|---|
| `mercedesw13_spa ...` | Mercedes W13 | Spa (523) | Offline testing | 479 s, 4 laps | 32 MB | 1 |
| `fordmustanggt3_spa ...` | Ford Mustang GT3 | Spa (523) | Practice (online) | 664 s | 44 MB | 20 |
| `bmwm4gt3_spielberg ...` | BMW M4 GT3 EVO | Red Bull Ring (403) | Practice (online) | 474 s | 31 MB | 15 |
| `ferrari499p_daytona ...` | Ferrari 499P | Daytona road (192) | Practice (online) | 7 s | 0.5 MB | 6 |

- Every file: 60 Hz, 292 channels, 1,121 bytes per row (W13)
- Raw size ~67 KB per second (~240 MB per hour). Keeping ~15 channels: ~3.6 KB per second
- Two cars at the same track (523): the F1 vs GT3 comparison case

## Channels we need (all present)

| Channel | What | Notes |
|---|---|---|
| `SessionTime` | Seconds since the session started | Row time |
| `Lap`, `LapCurrentLapTime` | Lap number, time into the lap | Split laps on `Lap` changing |
| `LapDist`, `LapDistPct` | Meters / fraction into the lap | What comparisons line up on |
| `Speed` | m/s | |
| `Throttle`, `Brake` | 0..1 | |
| `SteeringWheelAngle` | Radians | Real F1 data has no steering |
| `Gear`, `RPM` | | |
| `Lat`, `Lon` | GPS position | Track map |

## Privacy

- Telemetry channels are only the user's own car: 286 single-value channels and one with 6 values, no per-car (`CarIdx...`) arrays. Those exist in iRacing's live SDK, not in `.ibt` files (checked Nov 16, corrects an earlier note)
- But online sessions list every driver in the session info: name, iRacing id, iRating, license, club, team, car, paint designs, incidents, and some lap times (`ResultsPositions`). 20 drivers in the Mustang file
- So the reader keeps only the user's own car (`DriverCarIdx`) and the track / car info. Nothing about other drivers goes into the store or into an export

### Other drivers' telemetry (idea, not planned)

Seeing a faster driver's telemetry would be useful. Where it could come from, and the catch:

| Source | What you'd get | Concern |
|---|---|---|
| `.ibt` files | Nothing: only identity and some lap times | Their identity is personal data, so it's stripped |
| iRacing live SDK, per-car arrays during a session | Other cars' lap distance, position, and some state (gear, RPM, steering, as far as I know), no throttle or brake | Recording people who never agreed to it. Check iRacing's terms before even trying |
| Faster drivers who choose to share (friends, an opt-in "publish my laps") | Full telemetry | None if they agreed. This is how free sites like Garage 61 do it |
| Paid reference laps (VRS datapacks and others) | Full telemetry | Their content, not ours to copy or redistribute |

- The only clean route is consent: drivers share their own laps on purpose. That fits the file sharing model already
- Names and ids are personal data in privacy law (GDPR in the EU), which is why they never go into the store

## The reader (`crates/racedata/src/ibt/`)

| Part | What |
|---|---|
| `file.rs` | `IbtFile::open` / `parse`: header, channels, session info text, rows. Every offset checked, a file cut mid-row keeps its whole rows |
| `yaml.rs` | The YAML subset iRacing writes. Never fails: lines it can't read are skipped (names aren't quoted, so it isn't always valid YAML). List items at the same indent as their key |
| `session.rs` | `SessionInfo`: track, track id / length, the user's own car and customer id, iRacing's splits, session id (start time). Reads nothing about other drivers |
| `laps.rs` | `split_laps`, `sector_times`, `crossing_time` |

Laps, from what the real files show:
- `Lap` goes up in the same row where LapDistPct wraps from ~1.0 to ~0.0
- Lap 0 is the out lap from the pit box, the last lap ends when the driver leaves the car
- Leaving the car writes one glitch row (Lap 0, LapDistPct 0), then the car shows up at the pit box (0.0384 at Spa): rows with a lap number below the highest so far are dropped
- Complete = starts and ends with a line crossing (the very next row, the fraction wrapping), no reset (a jump of more than 0.02 forward or 0.005 back between rows), no off-track rows. Only complete laps get lap and sector times
- Lap start = iRacing's own clock (`SessionTime - LapCurrentLapTime`), falling back to the interpolated crossing. Sector lines are interpolated. Details in [TRACKS.md](TRACKS.md)

| Real file | Complete laps | Ours vs iRacing |
|---|---|---|
| W13, Spa | 2 (2:45.172, 2:04.773) | Same to 0.1 ms |
| Mustang GT3, Spa | 3 (2:20.812, 2:19.375, 2:19.161) | Same to 0.1 ms |
| BMW M4 GT3, Red Bull Ring | 3 | |
| Ferrari 499P, Daytona | 0 (7 s file) | |

## Tools

- `python3 -I scripts/ibt_inspect.py <file.ibt>`: header, row count, length
- `--channels`: every channel with type, count, unit, description
- `--yaml`: the session info
- `--samples N`: N rows spread over the file, the channels above
- `cargo run -p racedata --example ibt_laps -- crates/racedata/data/<file>.ibt`: the Rust reader's view, every lap with sector times by the key sectors and by iRacing's splits
- `cargo run -p racedata --example import -- <store dir> crates/racedata/data/*.ibt`: imports the files into a store, then reads each fastest lap back ([IMPORT.md](IMPORT.md))
- `--laps` on the inspector: rows, first / last lap fraction, pit road rows per lap, and every lap change

## Open questions

- Laps: done, partial laps are marked incomplete
- Sectors: decided, official F1 lines in the keys, iRacing's computed too. See [TRACKS.md](TRACKS.md)
- `TrackNumTurns` is 19 in the W13 file and 21 in the Mustang file for the same track: don't rely on it

## See also

[PRODUCT.md](PRODUCT.md) · [OVERVIEW.md](OVERVIEW.md)
