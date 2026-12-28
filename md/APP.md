# The app (LSM-KV)

The desktop app: Tauri 2 (a Rust window with a web view) and a React + TypeScript UI. It works like VRS's telemetry viewer (VRS screens 1-4; [PRODUCT.md](PRODUCT.md)).

**Status:** shell + lap picker done (PR #33, Dec 16). The analysis screen (map, inputs, charts, playback) PR #34, Dec 16.

## Layout

| Where | What | Built / tested |
|---|---|---|
| `crates/app-core` | Everything the app asks for: home rows, sessions, laps, compare, .ibt import, delete, OpenF1 lists and background downloads, track edge builds. Plain Rust, no Tauri | In Docker, with the workspace (54 tests) |
| `app/src-tauri` | The window: one thin Tauri command per app-core call, the store opened at start | Natively on the Mac. Outside the workspace: Tauri needs a desktop, Docker has none |
| `app/src` | The UI: screens, `api.ts` (typed commands), `format.ts` (numbers on screen), `analysis.ts` (the analysis screen's math: cursor, zoom, playback clock, charts) | `npm test` (Vitest, 39 tests), `tsc` |

app-core holds the logic so it can be tested in Docker like the rest. The Tauri layer has no logic of its own to test.

## Screens

| Screen | What's on it |
|---|---|
| Home | One row per track + car: track outline, last driven, sessions, laps, driving time. Newest first |
| Sessions | One track + car: started, laps, fastest lap, driving time. Click a row to compare from that session, or delete one (asks first, can't be undone) |
| Lap picker | Target (blue) and Comparison (red). Each side: Me or F1, then a session (or F1 driver), then a lap, as dropdowns. Swap. Once both sides have a lap the analysis opens by itself |
| Get an F1 driver | Under the picker: the OpenF1 sessions at this track's circuit (2023 on, started by now), a session's drivers, Download |
| Analysis | VRS screen 4, below |

- Only clean laps can be picked: finished, timed, not through the pits
- The Target starts on the session's fastest lap when you come from a session's Compare
- The title shows the official lap times and their difference. The segment bar's FULL TRACK is measured on the 1 m grid, so it can be a few hundredths off
- Back from the analysis: the picker with the laps as they start (the session's fastest lap, no comparison), so picking again opens it again

## The analysis screen

```
[ FULL TRACK | S0 | T1 | ... | T18-19 ]  [ ‹ ] [ LAPS ] [ › ]
Target lap 2:04.773 vs Comparison lap 1:46.168 ▾ = +18.605s · segment, m · cursor m
+----------------------+  +------------------------------------------+
| map                  |  | Speed      | chart, x in m               |
|                      |  | Throttle   |                             |
+----------------------+  | Brake      |  ... scrolls                |
| wheel  pedals  gear  |  |                                          |
+----------------------+  +------------------------------------------+
[ play ] [ 1x ] [------ slider ------]                0:47.763 / 0:47.764
```

| Part | What |
|---|---|
| Segment bar | Target - comparison per segment (red: target slower). A click zooms the map and every chart to it, FULL TRACK back out. ‹ › step through |
| LAPS, or the laps in the title | The lap panel: both sides' pickers over the screen. A changed lap reloads the analysis in place |
| Map | The track's surface between its real edges, with kerbs and the OSM credit ([TRACK_EDGES.md](TRACK_EDGES.md)). A grey 12 m band along the target's line while they're built, with the build's progress. The target solid blue, the comparison dashed red, a dot per car. F1 against sim: the fitted line, with a note. The cars are HTML dots over the SVG: WebKit left moving SVG circles behind (a second dot, slivers along the path) |
| Inputs | Steering wheel (the target's, OpenF1 has none), throttle and brake bars (blue / red), both gears and RPM |
| Charts | uPlot, x in meters: speed (km/h), throttle, brake (%), gear, RPM, steering (degrees), turn radius (m), line distance (m, marks at 0.5 / 1 m). Each with a label column: the difference at the cursor big, both laps' values under it |
| Cursor | One for every chart and the map, a grid index. Stays where it was when the mouse leaves (VRS) |
| Playback | Play / pause, 0.25x-4x, a slider. A clock in the target's seconds: both cars start the range together, each at its own pace, so the gap shows on the map. With a segment picked it plays that segment |

- Data from app-core's `compare` ([COMPARE.md](COMPARE.md)): the UI converts units only (m/s to km/h, 0..1 to %, rad to degrees)
- The charts are made once per lap pair and only told the range and the cursor after that. A zoom or a cursor set in code isn't reported back as a mouse move

## Screenshots

| Screen | Picture |
|---|---|
| Home | ![Home](images/home.png) |
| Sessions | ![Sessions of one track and car](images/session.png) |
| Lap picker | ![The picker with the target picked](images/picker.png) |
| Comparison driver list | ![F1 drivers already in the store](images/picker-driver.png) |
| OpenF1 sessions | ![OpenF1 sessions at Spa](images/openf1-sessions.png) |
| OpenF1 drivers | ![A session's drivers, with Download](images/openf1-drivers.png) |
| After a download | ![A downloaded driver in the list, "in the database"](images/picker-downloaded.png) |
| Analysis, full lap | ![The analysis screen on the full lap](images/analysis.png) |
| Analysis, one sector | ![The analysis screen on sector T8-9](images/analysis-sector.png) |
| Replay | ![Replay of sector T8-9](images/replay.gif) |

## OpenF1 downloads

A driver downloads and loads into the store on a thread of its own, so you keep picking your own lap meanwhile:

```
downloading 2 / 5  ->  loading into the database  ->  ready, 22 laps
                                                     or failed: why
```

- The UI asks for the list of downloads every half second while one is running
- Files already in the cache count as done. A driver already in the store is ready straight away
- A failed download can be started again
- A session still to come has no drivers in OpenF1 yet (a 404): "OpenF1 has no drivers for this session yet"
- The F1 track comes from the Target's track through the track table (`openf1_circuit_key`). A track that isn't an F1 circuit says so

## Where the data lives

| What | Default | Override (for development) |
|---|---|---|
| The store | `~/Library/Application Support/app.lsm-kv/store` | `LSM_KV_STORE` |
| OpenF1 cache | `~/Library/Application Support/app.lsm-kv/openf1` | `LSM_KV_OPENF1` |
| Imagery tiles + OSM answers (a cache store, safe to delete) | `~/Library/Application Support/app.lsm-kv/tile-cache` | `LSM_KV_TILE_CACHE` |

## Running it

Needs Node 22+ and Rust on the Mac (not Docker).

```
cd app
npm install
npm run tauri dev                     # the app, with the default store

# against a copy of a local store (crates/racedata/data is git ignored)
cp -R ../crates/racedata/data/store-compare /tmp/store-app
LSM_KV_STORE=/tmp/store-app LSM_KV_OPENF1=../crates/racedata/data/openf1 npm run tauri dev

npm test                              # Vitest
npx tsc --noEmit                      # types
```

- `npm run tauri dev` reloads the UI on save and rebuilds the Rust side on change
- npm 11.0.0 crashes on install (`Cannot read properties of null (reading 'edgesOut')`, an npm bug). Update npm (`npm i -g npm`) or run `npx npm@latest install`

## Errors

Every app-core error becomes one sentence the UI shows as it is (`AppError { message }`): "this session is already imported", "pick two different laps", "OpenF1 didn't answer (...)".

## Decisions

| Decision | Why |
|---|---|
| Tauri 2, not 3 | 3 is still alpha (Dec 2026) |
| Logic in app-core, Tauri thin | Tested in Docker with everything else |
| The app runs natively, tests stay in Docker | The window needs macOS. CI builds the UI's types and tests on Linux |
| Slow commands are `async` | They run off the window's thread, the UI keeps drawing |
| Track edges built after import, polled by the map | [TRACK_EDGES.md](TRACK_EDGES.md) |
| Downloads polled, not pushed | Simple: a list behind a lock, the UI asks. Events can come later |
| Dropdowns for session / driver / lap | Like VRS |
| Charts with uPlot (PR #34) | Fast with thousands of points |
| One cursor in React state, not uPlot's sync | A chart reports the mouse, the screen tells every chart and the map where to draw. uPlot's sync passed zooms on as mouse moves (the cursor jumped to a segment's end) |
| VRS layout: segment bar, map + inputs left, charts right, playback | Like VRS screen 4 |
| Chart order: speed, throttle, brake, gear, RPM, steering, turn radius, line distance | Picked Dec 16, RPM added after gear (PR #35). No time delta chart (the segment bar and title have it). RPM and steering only when a lap has them |
| The analysis opens by itself, no Compare buttons | Picked Dec 16: two laps picked is enough. Session rows are clickable |
| Picks live in `screens/Compare.tsx`, shared by the picker and the analysis | The lap panel and the picker change the same laps |
