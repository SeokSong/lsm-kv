# OpenF1 import

**Status:** Import done Dec 3 (branch `openf1-import`): 104 tests, Verstappen's Spa 2023 qualifying imports from the real API. ROADMAP milestone 1, step 4. Three PRs: this import, then F1 laps in the comparison, then delete session.

## What it is

- One F1 driver's session from [OpenF1](https://openf1.org) (2023 onward) into the store, all or nothing, next to the user's sim laps
- The user picks a weekend, a session, a driver. Only that driver's data is fetched
- For the first demo: Verstappen's laps from Spa 2023 qualifying (session 9135), any of them pickable

```
fetch (5 requests, cached in data/openf1/<session>/...)
  -> laps (official times, pit out flag)
  -> car_data (~3.7 Hz): lap distance from speed x time -> sectors -> 0x01 chunks
  -> location (~3.7 Hz): the same sector time ranges           -> 0x02 chunks
  -> 0x03 session metadata (only if not there yet), 0x04 driver metadata + laps
  -> one bulk load per driver
```

## Decisions (Dec 3)

| # | Decision | Why |
|---|---|---|
| 1 | Qualifying for the demo, any lap pickable | A flat-out lap compares best with a sim hot lap |
| 2 | One driver of one session per fetch, on demand | Small (~5 MB of JSON), the user picks what they want |
| 3 | Rust, fetch and import | Python can't write the store, the app is Rust (Tauri) |
| 4 | Fetch to a cache folder, import from the cached files | The import is testable offline with saved files |
| 5 | Delete session is its own PR (the third) | A store feature, written by the user |
| 6 | Lap distance from speed x time, scaled to the lap | Decided in DESIGN.md. Matches the official sector lines within ~5 m on flying laps |
| 7 | Every lap is stored, with flags | Same as the .ibt import |
| 8 | Both sector cuts built: lap-fraction lines (like sim) and official sector times. The metadata records which | To try both on real laps, then decide |
| 9 | Telemetry and position cut separately, by the same sector times | OpenF1 samples them at different moments |
| 10 | OpenF1 throttle -> `throttle` (5), brake -> `brake` (6) | Shown as the pedal. OpenF1's throttle is "% of max engine power", closer to what the car got |
| 11 | Metadata: 0x03 per session, 0x04 per driver with the laps | DESIGN.md layout. F1 drivers' names are public |
| D1 | HTTP with `ureq` | Small and blocking, no async runtime for 5 requests |
| D2 | Times: microseconds since the session's start (`date_start`) | Like sim's session time |
| D3 | 0x03 written only when it's not in the store yet | Every driver of a session shares it: written again it would make the bulk load fail as an overlap |
| D4 | Test data: 3 real laps of Verstappen's qualifying (12 pit out, 13, 21 pole), 390 KB | Public timing data, offline tests |

## Fetch

| Request | For |
|---|---|
| `meetings?year=Y` | the weekends to pick from |
| `sessions?meeting_key=M` | that weekend's sessions |
| `drivers?session_key=S` | who drove (number, name, team) |
| `laps`, `car_data`, `location` with `session_key=S&driver_number=D` | the driver's data |

Cache layout, each file fetched once:

```
data/openf1/<session>/session.json
data/openf1/<session>/drivers.json
data/openf1/<session>/<driver>/laps.json
data/openf1/<session>/<driver>/car_data.json
data/openf1/<session>/<driver>/location.json
```

## Laps

- A lap's rows: samples from its `date_start` to the **next lap's `date_start`** (a real line crossing). The last lap: to `date_start + lap_duration`
- Why not `date_start + lap_duration`: on a pit out lap in qualifying, `date_start` is when the car left the garage but `lap_duration` counts from the previous lap's end, garage time included. Measured on session 9135: laps 9, 12, 17, 20 run 21-611 s past the next lap's start that way. In the race (9141) every lap ends exactly where the next starts
- A lap without `lap_duration` (the out lap from the garage) is incomplete
- Samples outside every lap (the car in the garage before the session) aren't stored
- Complete: `lap_duration` and all three sector times present

## Lap distance

- Speed x time across the lap (trapezoids), plus the bit before the first sample and after the last at their speed, scaled so the lap is exactly 1: `lap_dist_pct`
- `lap_dist` = `lap_dist_pct` x the real lap length, from the track table (`f1_lap_length_m`, Spa 7004 m)
- Measured on Spa 2023 qualifying (`scripts/openf1_cut_compare.py`): on flying laps the official sector ends fall within -6..+10 m of the lines. In the pit lane it's wrong (lap 12: +155 m, +504 m): the pit lane isn't the track

## Sectors: two cuts

Both give the two moments where S2 and S3 start, then both streams are cut at those moments:

| Cut | S2 / S3 start |
|---|---|
| `Lines` | the first sample time where `lap_dist_pct` passes the track table's F1 lines (0.3231, 0.7244 at Spa), interpolated. Like sim: never goes back |
| `Official` | counted back from the lap's end (the next lap's start): S3 = end - sector 3, S2 = S3 - sector 2. Forward from `date_start` gives the same on a normal lap, and is wrong by the garage time on a pit out lap |

- A lap missing official sector times (the out lap) uses the lines either way
- An OpenF1 sector is ~150 samples: always one chunk (chunk 0)

## Channels

| Stream | Column (id) | OpenF1 | Stored as |
|---|---|---|---|
| 0x01 | time (1) | `date` | u32, us since the chunk's start |
| | lap_dist (2), lap_dist_pct (3) | computed | f32 |
| | speed (4) | `speed` | f32, km/h -> m/s |
| | throttle (5), brake (6) | `throttle`, `brake` | f32, / 100 |
| | gear (8) | `n_gear` | i8 |
| | rpm (9) | `rpm` | f32 |
| | drs (10) | `drs` | u8, OpenF1's value |
| 0x02 | time (1) | `date` | u32 |
| | x, y, z (23-25) | `x`, `y`, `z` | f32, OpenF1's units |

No steering, clutch, or "what the car got" columns: OpenF1 doesn't have them.

## Keys (DESIGN.md section 6)

| Key | Value |
|---|---|
| `0x01` / `0x02` \| session u32 \| driver u16 \| lap u16 \| sector u8 \| chunk u16 (12 B) | chunks |
| `0x03` \| session (5 B) | session TOML: meeting, session name and type, date, circuit, sector lines, lap length |
| `0x04` \| session \| driver (7 B) | driver TOML: number, name, acronym, team, `sector_cut`, laps (`LapMeta`: official sector times, pit out, start time in session seconds) |

A second driver of the same session: its 0x01 / 0x02 / 0x04 keys don't overlap the first driver's (the driver number is in them), and 0x03 is already there so it isn't written.

## Code

| File | What |
|---|---|
| `openf1/time.rs` | OpenF1's dates to unix microseconds |
| `openf1/types.rs` | the JSON, and one driver's session loaded from the cache |
| `openf1/laps.rs` | laps (end at the next lap's start), lap fraction from speed x time, both cuts |
| `openf1/chunks.rs` | a sector's rows, split at max_rows, as telemetry / position chunks |
| `openf1/metadata.rs` | 0x03 / 0x04 TOML |
| `openf1/import.rs` | `import_openf1(store, cache, session, driver, cut)`: one bulk load, 0x03 only if new |
| `openf1/fetch.rs` | the lists (meetings, sessions, drivers) and the five files, with the download passed in (`http_get` uses ureq, tests a fake) |
| `keys.rs` | `f1_chunk_key`, `f1_session_key`, `f1_driver_key`, `f1_lap_range` |
| `examples/openf1.rs` | `meetings <year>`, `sessions <meeting>`, `drivers <session>`, `import <store> <session> <driver> [lines\|official]` |

## Measured on the real API (Dec 3)

- Spa 2023 is meeting 1216. Qualifying 9135, race 9141
- Verstappen, qualifying: 22 laps, 17 complete, 132 chunks, 509 KB in the store. Lap 21 (pole) 106.168 s: 31.204 / 45.697 / 29.267
- A second driver of the session (Leclerc): 3 files fetched (session and drivers are shared), 0x03 not written again
- The two cuts on the pole lap: at most 2 samples per sector in a different place. On a pit out lap they differ (the lap fraction drifts in the pit lane)
- The race-measured F1 lines hold on qualifying data (speed based, not x / y) within ~5 m on flying laps: evidence against a large bias (TRACKS.md)

## Tests

- Saved data in `crates/racedata/testdata/openf1/9135/` (laps 12, 13, 21 of driver 1, both drivers' entries)
- Dates, both cuts, both streams, keys, metadata, 0x03 written once, a second driver in the same session, a lap without `lap_duration` (edited in the test)
- The network isn't tested in CI: the fetch is a thin layer over the cache layout

## See also

[DESIGN.md](DESIGN.md) section 6 · [IMPORT.md](IMPORT.md) · [TRACKS.md](TRACKS.md) · [READ.md](READ.md) · [PRODUCT.md](PRODUCT.md)
