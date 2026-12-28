# Roadmap

**Written:** Nov 16. A short reference for staying on course. Update the status column as things land, don't add detail here (that goes in the component docs).

## North star

Compare my own sim telemetry against real F1 drivers and against friends. One Windows app, lsm-kv embedded, no server, friends share by file ([PRODUCT.md](PRODUCT.md)).

## Off-course check

Before starting something, it should pass at least one:
- Does it get the first demo closer (milestone 1)?
- Is it needed so the data stays correct (durability, recovery, imports from other PCs)?
- Is it the database depth the resume needs (compaction, crash tests)?

If none: it waits. Examples that wait for now: group commit, `Mutex` vs `RwLock`, a sync server, public leaderboards.

## Milestones

| # | Milestone | Done when | Status |
|---|---|---|---|
| 0 | The store | WAL, memtables, flush, SSTables, manifest, recovery, merge iterator, bulk load | Done (Nov 16) |
| 1 | First demo | My W13 lap at Spa against Verstappen's 2023 lap on the v1 comparison screen (PRODUCT.md): map with both cars, delta, speed, throttle, brake, gear, RPM, steering, inputs widget, shared cursor, sector times | Done Dec 16 (PRs #34-#35): every item on screen in the app |
| 2 | Sharing | A friend exports a session, I import it, we compare | |
| 3 | Store depth | Leveled compaction + its thread, `kill -9` crash tests, property tests | Done Dec 28: compaction Dec 27 (PR 4c), its thread (PR #39), `kill -9` and property tests (PR #40) |
| 4 | Ship to friends | Windows build + CI, installer, `.ibt` folder picker, session list | |
| 5 | Later | Live collection (iRacing SDK), consent-based sharing of faster drivers' laps, a sync server if needed | |

## Milestone 1, in order

| Step | What | Doc |
|---|---|---|
| 1 | Value encoding: column chunks, the channel catalog (Rust). Done Nov 17 | [CHUNK.md](CHUNK.md) |
| 2 | `.ibt` reader (Rust): own car only, laps, sectors (done Nov 17). Workspace split into `lsm-kv` + `racedata` (Nov 18). Import done Dec 2 | [IBT.md](IBT.md), [TRACKS.md](TRACKS.md), [IMPORT.md](IMPORT.md) |
| 3 | `scan(start, end)`. Done Nov 22 | [SCAN.md](SCAN.md) |
| 4 | OpenF1 fetch for one race, with a cache cap. Lap distance computed at ingest. Fetch + import done Dec 3 (any session, one driver at a time). Sectors at the lap-fraction lines only (Dec 14) | [OPENF1.md](OPENF1.md) |
| 5 | Lap processing: both laps on a distance grid, delta, sector times. Python prototype first, then in the app. Reading laps back + export done Dec 2. Python prototype of the v1 screen done Dec 3 (`prototype/`). F1 laps read, exported and compared Dec 14: my W13 vs Verstappen's pole lap on screen. In Rust Dec 16 (`racedata::compare`, VRS segments, line distance, turn radius) | [COMPARE.md](COMPARE.md), [PRODUCT.md](PRODUCT.md), [READ.md](READ.md) |
| 6 | UI (Tauri + uPlot): the v1 comparison screen. App shell, home, sessions, lap picker, F1 downloads done Dec 16 (PR #33). Analysis screen done Dec 16 (PR #34): segment bar, map, inputs, uPlot charts, playback, lap panel. F1 laps moved to where their line really is on the sim's | [APP.md](APP.md), [PRODUCT.md](PRODUCT.md) |

## Milestones 2-4, rough order

- Delete a session: done Dec 16 ([DELETE.md](DELETE.md))
- Export a session (milestone 2)
- Windows support (`seek_read`, no directory fsync, Windows CI). Was planned before compaction's thread, the thread came first (Dec 28). Compaction's file deletes need the same Windows check as flush's
- Compaction core (4c): done Dec 27. Its thread (4d): done Dec 28
- Crash tests, property tests: done Dec 28 (PR #40). Cross-segment seq check at open: to do
- Real track edges on the map: done Dec 28 (PR #41, [TRACK_EDGES.md](TRACK_EDGES.md))
- Installer, folder picker, session list

## Decisions that shape everything

| Decision | Where |
|---|---|
| Local app, no server, sharing by file | [PRODUCT.md](PRODUCT.md) |
| Any car vs any car, line up by track + lap distance pct | [PRODUCT.md](PRODUCT.md) |
| iRacing `.ibt` for my driving, OpenF1 2023+ for F1 | [IBT.md](IBT.md), [OVERVIEW.md](OVERVIEW.md) |
| Keys, sim namespaces, column chunks, raw samples | [DESIGN.md](DESIGN.md) |
| Other drivers' identity never stored, faster drivers only by consent | [IBT.md](IBT.md) |
| Leveled compaction, split by namespace + session | [COMPACTION.md](COMPACTION.md) |
| Development in Docker (Linux), users get a native app | [DEVELOPMENT.md](DEVELOPMENT.md) |
| Workspace: `lsm-kv` (store) + `racedata` (racing), versions in `[workspace.dependencies]` | [OVERVIEW.md](OVERVIEW.md) |
| UI: Tauri + uPlot, lap processing prototyped in Python | [PRODUCT.md](PRODUCT.md) |
