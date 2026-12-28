# lsm-kv

[![CI](https://github.com/SeokSong/lsm-kv/actions/workflows/ci.yml/badge.svg)](https://github.com/SeokSong/lsm-kv/actions/workflows/ci.yml)

A log-structured merge-tree (LSM) key-value store written from scratch in Rust, and a desktop
app built on it that compares sim racing laps (iRacing) against real Formula 1 laps (OpenF1).

![The analysis screen: a sim lap at Spa against an F1 lap, with the sector deltas, the track map and the speed, throttle, brake and gear traces](md/images/analysis.png)

The store works the way LevelDB and RocksDB do. Writes go to a write-ahead log and an
in-memory table. A background thread flushes them to sorted files on disk, and leveled
compaction, on a second background thread, keeps reads fast as the files pile up. The store is crash safe at every step,
and every step has a test. The app imports racing telemetry into it and puts two laps side
by side: time delta, speed, throttle, brake, gear, steering, and both cars on a track map.

## Architecture

```
put / delete --> WAL (append + fsync) --> active memtable
                                              | full
                                              v
                              frozen memtable queue --> flush thread --> L0 SSTable
                                                                            |
                                                       compaction --> L1 ... L6

get:  active memtable -> frozen memtables -> L0 (newest first) -> one file per level L1..L6
scan: k-way merge over every layer, newest version of each key
```

| Part | What it does |
|---|---|
| WAL | Every write is appended with a CRC-32 and fsynced before it's acknowledged. Replay cuts off a torn tail and reports corruption with its file offset |
| Memtable | A sorted in-memory map (BTreeMap) of values and tombstones, with sequence numbers |
| Flush | A background thread writes full memtables to SSTables, with retries and backpressure |
| SSTable | An immutable sorted file: 16 KiB prefix-compressed blocks, an index, a bloom filter, a footer, and a CRC on every section. Written to a tmp file, fsynced, then renamed |
| Manifest | The list of live files, with their level, key range and seq range. Rewritten whole and atomically (tmp + rename) |
| Recovery | Open loads the manifest, deletes orphaned files, and replays the WAL segments |
| Merge iterator | Heap-based k-way merge of memtables and SSTables. The newest seq wins |
| Leveled compaction | 7 levels. L0 files may overlap, L1-L6 files never do. Output files split at session boundaries, so most compactions are trivial moves (a manifest edit, no rewrite). A tombstone is dropped once no deeper file can hold its key. Runs on its own thread whenever a level needs it |
| Bulk load | A finished session is written straight to SSTables and listed at the bottom level in one manifest save. About 25x faster than puts |
| Delete session | Drops a session's files from the manifest in one save, with no tombstones |

Concurrency uses three locks, always taken in the same order, and 13 written rules: no file I/O
under the state lock, readers never take the WAL lock, nobody waits for compaction, and so on.
A deadlock test was checked to fail when a rule is broken. See
[md/CONCURRENCY.md](md/CONCURRENCY.md).

## Design decisions

| Decision | Why |
|---|---|
| LSM, not a B-tree | Telemetry is write-heavy and append-mostly. An LSM turns random writes into sequential ones |
| Leveled, not size-tiered compaction | The main query is a scan of one lap. Size-tiered leaves every file overlapping, so that scan would read all of them. The data is small (~13 MB per race), so leveled's extra writes are cheap |
| Split output files by namespace + session | Keys sort by session, but data arrives in time order. Without the split, every new file overlaps all the old data and compaction rewrites it over and over |
| get goes by level, not by newest file | A deep file can have a higher max seq than a file above it and still hold an older version of a key. A test reproduces the stale read |
| Bulk load for finished sessions | They don't need the WAL, the memtable or compaction (RocksDB's `IngestExternalFile` does the same) |
| Delete by dropping files | Sessions never share a file, so deleting one is a manifest edit, not millions of tombstones |

The full design: [md/DESIGN.md](md/DESIGN.md) and [md/COMPACTION.md](md/COMPACTION.md).

## Numbers

Measured with criterion on a Mac. The same benchmarks run on Linux x86 in
GitHub Actions ([md/BENCHMARKS.md](md/BENCHMARKS.md)).

| Measure | Result |
|---|---|
| `put` with fsync | ~3.1 ms (~320 puts/s). fsync is ~99.9 % of it |
| Group commit, 64 records per fsync | ~20,000 records/s |
| SSTable get, key present / missing | ~2.1 us / ~0.2 us (the bloom filter makes misses ~9x faster) |
| Flush a full 32 MiB memtable | ~40-57 ms |
| Write amplification, Spa 2023 race (17.7 MB) | 2.91 with puts (WAL + flush + compaction), 1.00 with bulk load |
| Bulk load against puts | ~25x faster |
| Lap times against iRacing's own | within 0.5 ms |

## The app

- Imports iRacing `.ibt` telemetry files (60 Hz): splits laps, times the sectors, and stores
  each lap as column chunks
- Downloads real F1 telemetry from [OpenF1](https://openf1.org) (2023 on) on a background thread
- Lines two laps up on a 1 m distance grid: time delta, speed, throttle, brake, gear, RPM,
  steering, turn radius, racing line distance, braking points
- Fits the F1 car's line onto the sim track's map. The two sources use different coordinate
  systems
- Draws the real track on the map: its edges and kerbs, measured from OpenStreetMap and free
  aerial imagery by [track-edges](https://github.com/SeokSong/track-edges) after an import
- Tauri 2 + React + TypeScript, with uPlot charts. A track map shows both cars, there's
  playback, and one cursor runs across every chart

Replay of one sector: both cars move on the map while the cursor runs across every chart.

![Replay of the T8-9 sector at Spa](md/images/replay.gif)

| Home | Picking two laps | Getting an F1 driver |
|---|---|---|
| ![Home: one row per track and car](md/images/home.png) | ![The lap picker, target and comparison](md/images/picker-downloaded.png) | ![OpenF1 sessions and drivers at Spa](md/images/openf1-drivers.png) |

The lap math was prototyped in Python first ([prototype/](prototype/)), then ported to Rust.
A golden test checks the Rust results match the prototype's to 1e-9.

## Layout

| Path | What's in it |
|---|---|
| [crates/lsm-kv](crates/lsm-kv) | The database. It knows nothing about racing: bytes in, bytes out |
| [crates/racedata](crates/racedata) | Telemetry formats (`.ibt`, OpenF1), import, keys, lap comparison |
| [crates/app-core](crates/app-core) | Everything the app asks for, as plain Rust that's tested in Docker |
| [app/](app) | The desktop app: a Tauri window and the React UI |
| [md/](md) | One design doc per component |

## Tests

- 683 Rust tests: 302 for the store, 348 for racedata, 33 for app-core. Also 29 UI tests
  (Vitest) and 37 Python tests for the prototype
- Crash tests at every step of a flush and a compaction, a deadlock test, and golden tests
- `kill -9` tests: a process killed mid-write, then every acknowledged write checked
- A property test (proptest): random sequences of puts, deletes, flushes, compactions, crashes,
  drops and bulk loads, checked against a `BTreeMap` after every step
- The compaction tests were checked by breaking the code on purpose: each break makes a test fail
- CI runs on Linux and macOS

## Running it

The workspace builds and tests in a Linux Docker container:

```
./scripts/check.sh                                  # fmt, clippy, every test, benches build
docker compose run --rm -T dev cargo test -p lsm-kv
```

The app runs natively (Node 22+ and Rust on the Mac):

```
cd app
npm install
npm run tauri dev
```

More in [md/DEVELOPMENT.md](md/DEVELOPMENT.md) and [md/APP.md](md/APP.md). F1 data comes from
OpenF1 at runtime and is never committed.

## What's next

- Real track edges on the map, from OpenStreetMap and free aerial imagery
- A Windows build, and sharing sessions with friends by file
