# The app (LSM-KV)

The desktop app: Tauri 2 (a Rust window with a web view) and a React + TypeScript UI. It works like VRS's telemetry viewer (VRS screens 1-3 so far; [PRODUCT.md](PRODUCT.md)).

**Status:** shell + lap picker done (PR #33, Dec 16). The analysis screen (map, charts) is PR #34.

## Layout

| Where | What | Built / tested |
|---|---|---|
| `crates/app-core` | Everything the app asks for: home rows, sessions, laps, compare, .ibt import, delete, OpenF1 lists and background downloads. Plain Rust, no Tauri | In Docker, with the workspace (30 tests) |
| `app/src-tauri` | The window: one thin Tauri command per app-core call, the store opened at start | Natively on the Mac. Outside the workspace: Tauri needs a desktop, Docker has none |
| `app/src` | The UI: screens, `api.ts` (typed commands), `format.ts` (numbers on screen) | `npm test` (Vitest, 15 tests), `tsc` |

app-core holds the logic so it can be tested in Docker like the rest. The Tauri layer has no logic of its own to test.

## Screens

| Screen | What's on it |
|---|---|
| Home | One row per track + car: track outline, last driven, sessions, laps, driving time. Newest first |
| Sessions | One track + car: started, laps, fastest lap, driving time. Compare from a session, or delete one (asks first, can't be undone) |
| Lap picker | Target (blue) and Comparison (red). Each side: Me or F1, then a session (or F1 driver), then a lap, as dropdowns. Swap, then Compare: both lap times, the difference, VRS's segment bar |
| Get an F1 driver | Under the picker: the OpenF1 sessions at this track's circuit (2023 on), a session's drivers, Download |

- Only clean laps can be picked: finished, timed, not through the pits
- The Target starts on the session's fastest lap when you come from a session's Compare
- The summary shows the official lap times and their difference. The segment bar's FULL TRACK is measured on the 1 m grid, so it can be a few hundredths off

## OpenF1 downloads

A driver downloads and loads into the store on a thread of its own, so you keep picking your own lap meanwhile:

```
downloading 2 / 5  ->  loading into the database  ->  ready, 22 laps
                                                     or failed: why
```

- The UI asks for the list of downloads every half second while one is running
- Files already in the cache count as done. A driver already in the store is ready straight away
- A failed download can be started again
- The F1 track comes from the Target's track through the track table (`openf1_circuit_key`). A track that isn't an F1 circuit says so

## Where the data lives

| What | Default | Override (for development) |
|---|---|---|
| The store | `~/Library/Application Support/app.lsm-kv/store` | `LSM_KV_STORE` |
| OpenF1 cache | `~/Library/Application Support/app.lsm-kv/openf1` | `LSM_KV_OPENF1` |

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
| Downloads polled, not pushed | Simple: a list behind a lock, the UI asks. Events can come later |
| Dropdowns for session / driver / lap | Like VRS |
| Charts with uPlot (PR #34) | Fast with thousands of points, synced cursors built in |
