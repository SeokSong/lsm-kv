# Compaction

**Status:** Built Dec 27. PR 4c-1: levels L0-L6, manifest version 2, get by level. PR 4c-2: `compact_once` / `compact_now` (picking, trivial move, merge, output split by session and size, tombstone rule, crash-safe swap). Merge iterator PR 4b ([MERGE.md](MERGE.md)), bulk load PR 4e. PR 4d (Dec 28): the compaction thread, compacting in the background whenever a level needs it (`compaction.auto`, on by default).

## Purpose

<!-- What problems does compaction solve? What happens if you never compact? -->

- The workload is append-mostly: telemetry is written once, no re-ingests of a session, deletes are whole sessions. Little garbage to reclaim
- The real cost without compaction is read amplification: every flush adds an SSTable, and a get or scan checks more and more files
- Also reclaims space from the few overwrites (an ingest restarted after a crash rewrites the same keys) and from deleted sessions

## The key-order problem

- Data arrives in time order (every car's sector 1, then sector 2, telemetry and position mixed), but keys sort as `namespace | session | car | lap | sector | seq`
- A memtable filled during sessions N .. N+2 covers `01 | N ...` to `02 | N+2 ...`. That range contains every older session's position data (`02 | older`)
- With plain first / last key ranges every new SSTable overlaps all old position data, and a range-based compaction rewrites it every time: write amplification grows with the database
- Fix: split output files at prefix boundaries (RocksDB's `SstPartitioner` does the same)

| Namespace | Split output at |
|---|---|
| `0x01` telemetry, `0x02` position | Namespace and session change, plus the 32 MiB size target |
| `0x03` session metadata, `0x04` driver map | Namespace change only. Tiny (a few KB), rewriting them is cheap |
| Sim data (reach goal, new namespaces) | Same as `0x01` / `0x02` |

- A file holding one session only overlaps files of the same session, whatever order sessions arrive in. Session ids don't need to increase (they don't: 2023 Bahrain 7953, Jeddah 7779)
- Most compactions become trivial moves: the file moves down a level in the manifest, nothing is rewritten

| | Namespace only | Namespace + session (chosen) |
|---|---|---|
| New files overlap | Old files whenever session ids arrive out of order | Only files of the same session |
| Compaction rewrites | Data of the sessions in between, often | Almost never |
| Get / scan of one session reads | Files holding other sessions too | That session's files only |
| Delete a whole session | Tombstone per key | Can drop whole files later |
| Files | Fewer, bigger | ~2 per session per flush, plus 2 small ones |

## Strategy

<!-- Size-tiered first? What triggers a compaction? Which SSTables get picked? -->

- Leveled, LevelDB style
    - L0: flushed files, may overlap, read newest `max_seq` first
    - L1 and deeper: files never overlap inside a level, each level 10x the one above (L1 = 10 x 32 MiB)
    - A get checks the L0 files whose range holds the key, then at most one file per level
- Rejected: size-tiered. Less writing, but every file overlaps, so a scan of one driver's race reads every file. Scans are the main query
- Data volume is small (~13 MB per race, ~300 MB per season), so leveled's extra writing is cheap

| Trigger (config) | Default |
|---|---|
| L0 -> L1 | L0 has 4+ files |
| L(n) -> L(n+1) | Level over its size target |
| Stall puts on too many L0 files | Not in v1, add when a benchmark shows it's needed (LevelDB: 12) |

- Picking inputs
    - L0 -> L1: an L0 file plus every older L0 file that overlaps it, plus the L1 files they overlap
    - Never an L0 file newer than the oldest frozen memtable still waiting to flush (rule 13, [CONCURRENCY.md](CONCURRENCY.md)). A retried flush could otherwise put older data in L0 after newer data moved to L1
    - L(n) -> L(n+1): one file plus the files it overlaps in the next level
    - No overlap in the next level: trivial move
- Output files never mix sessions: a new file whenever namespace + session (the first `split_prefix_len` bytes) change, as bulk load does. Delete session depends on it: `drop_ranges` refuses a file that sticks out of the session's ranges ([DELETE.md](DELETE.md))

## Merge

<!-- How do you merge several sorted SSTables? Which version of a key wins? -->

- K-way merge of sorted inputs (memtables and SSTables), the merge iterator from PR 4b, see [MERGE.md](MERGE.md). Also what `scan` uses ([SCAN.md](SCAN.md))
- Same key in several inputs: the highest seq wins, older versions are dropped (no snapshots, nobody can read them)

## Tombstones

<!-- When is it safe to drop a tombstone, and why? -->

- Dropped when no file in a deeper level than the output level holds its key in its key range (LevelDB's rule): no older value can sit below it. Compacting into L6 always drops them
- Anywhere else it stays, or an older value in a lower level would come back
- A trivial move keeps every tombstone: the file isn't read. Fine here: whole sessions are deleted by dropping files ([DELETE.md](DELETE.md)), not with tombstones

## Swapping in the result

<!-- How do the new SSTable(s) replace the old ones safely? What if you crash midway? -->

1. Write the outputs (tmp, fsync, rename, fsync dir) and open them, no lock
2. Change a copy of the manifest: outputs in (with level), inputs out. Save, keep the copy only if the save worked
3. Swap the SSTable lists under the State lock
4. Delete the inputs. A get still reading one holds its `Arc`, an unlinked open file stays readable

- Crash before step 2: the outputs aren't listed, open deletes them, the inputs are still live
- Crash after step 2: the inputs aren't listed anymore, open deletes them
- A trivial move is steps 2 and 3 only: the same files, a new level in the manifest, nothing written or deleted
- Right before step 2, under the manifest lock: every input still listed (a `drop_ranges` may have run while the outputs were written) and nothing new in the output level overlapping the outputs. Otherwise the outputs are deleted and it picks again, at most 3 times
- A failed output write deletes what it wrote and returns the error, the store is as it was and keeps working. A failed manifest save marks the store failed, same as a flush
- Manifest format version 2: each SSTable gets a level. Version 1 files load as everything in L0
- Locks and threads: [CONCURRENCY.md](CONCURRENCY.md), own compaction thread, never takes the WAL lock, nobody waits for it

## Bulk load (PR 4e)

- Built Nov 16, before compaction: see [BULK_LOAD.md](BULK_LOAD.md). Ingested files join the normal SSTable list until levels exist, then go to the bottom level

- Historical sessions are complete before ingest, so they can skip the WAL, memtable, L0, and compaction (RocksDB: `SstFileWriter` + `IngestExternalFile`)
    1. Sort the session outside the store (~13 MB per race, fits in memory)
    2. Write SSTables with `SstWriter`, split by namespace + session like flush
    3. `store.ingest(files)`: reserve a seq range, check nothing existing overlaps, list the files at the bottom level, save the manifest
- Overlap with existing data: refused, the caller uses puts. Historical sessions are ingested once, so this shouldn't happen
- Live data keeps the normal put path

## Write amplification

- Stats (`StoreStats`): WAL bytes, flushed bytes, compaction bytes read / written, compactions, trivial moves
- Write amplification = (WAL bytes + flushed bytes + compaction bytes written) / user bytes (keys + values)

Measured Dec 27: the 2023 Belgian GP race from OpenF1 (session_key 9141), every driver, loaded into two new stores. 20 drivers, 5003 chunks, 17.7 MB of keys + values.

- Puts: one put per chunk, in about the order the data comes in live (lap, sector, chunk, then every car's telemetry and position), 4 MiB memtable so it flushes and compacts, then `compact_now`
- Bulk load: one per driver, the way the import does it

| Measure | Puts | Bulk load |
|---|---|---|
| WAL fsyncs | 5003 (one per put) | 0 |
| Bytes written | 51.4 MB: WAL 17.8 + flushes 16.8 + compaction 16.8 | 17.8 MB |
| Write amplification | 2.91 | 1.00 |
| Compactions | 1 (L0 -> L1 merge, 4 files) | 0 |
| Files per level after, L0-L6 | 0, 2, 0, 0, 0, 0, 0 | 0, 0, 0, 0, 0, 0, 40 |
| Same answers for every key | 5003 / 5003 | 5003 / 5003 |
| Total time, Docker dev container | 0.6 s | 0.09 s |

- Every byte reaches the disk about 3 times with puts: once in the WAL, once in the flush, once in the L0 -> L1 merge. A deeper store adds one rewrite per level the data moves through: what bulk load skips by going straight to L6
- The puts' compaction merged everything into 2 files: one session, split at the namespace (telemetry, position)
- Bulk load: 2 files per driver (telemetry, position), side by side in L6, nothing to compact
- Time: the container's fsync is far faster than a real disk ([BENCHMARKS.md](BENCHMARKS.md)), so these times only compare CPU work. On the Mac a put's fsync is ~3 ms: the 5003 puts alone would be ~15 s, bulk load stays at a few fsyncs per file
- Rerun: `cargo run --release -p racedata --example write_amp -- <new out dir> 9141` (downloads cached in `crates/racedata/data/openf1`, git ignored, one request every 3 s)

## Interface

- `Store::compact_once() -> Result<Option<CompactionInfo>, StoreError>`: one compaction, `None` when no level needs one. The compaction thread calls this
- `Store::compact_now() -> Result<Vec<CompactionInfo>, StoreError>`: compacts until no level needs it
- `CompactionInfo { from_level, to_level, trivial_move, input_files, output_files, bytes_read, bytes_written, tombstones_dropped }`
- `Store::level_counts() -> Vec<usize>`: files per level, L0 first
- `StoreStats` gains `compactions`, `trivial_moves`, `compaction_bytes_read`, `compaction_bytes_written`
- `CompactionConfig { l0_trigger: 4, level1_bytes: 320 MiB, level_ratio: 10 }`, the `[compaction]` section of the config ([CONFIG.md](CONFIG.md)). Output files use `sstable.target_file_bytes` and `sstable.split_prefix_len` like bulk load

## Picking, as built

- Score per level: L0 its file count / `l0_trigger`, L1-L5 their bytes / their target. The highest score wins, L0 at 1.0 or more, the others above 1.0. L6 is never compacted
- L0: every L0 file older than the oldest frozen memtable still waiting (rule 13), all of them, plus every L1 file inside their key span
- L1-L5: one file, the next one after the level's cursor (wraps around, LevelDB's compact pointer), plus every file of the next level inside its key span
- The whole span, not each source file's own range: merged outputs cover the span, so a file in a gap between two sources has to come along
- Trivial move: nothing in the next level inside the span, and the sources don't overlap each other

## Tests

`crates/lsm-kv/src/store/compaction/tests.rs`, 29 tests (plus 22 level tests from 4c-1 in the manifest, store and ingest tests):

- When: a new store, L0 under the trigger, a level within its target, the bottom level: nothing to do
- L0 -> L1: merge keeps the newest version and its seq, apart files move without a rewrite, L1 files in the way (and in a gap between the sources) are merged too
- Outputs split at namespace + session and at the target size, L1 still valid on reopen
- Tombstones: dropped with nothing below, kept while a deeper file may hold the key, the tombstone and the value it hid both go
- Size targets: a level over its target moves a file down, files take turns, `compact_now` leaves every level within its target with the newest values, stats
- Rule 13: L0 files newer than a waiting memtable stay in L0, the newest value wins once it flushes
- Crash after writing the outputs (nothing changes), after the manifest save (kept), before deleting the inputs (nothing lost), a failed output write, a failed store
- Delete session after compaction, ingest beside compacted files, a drop during a compaction wins
- Checked by breaking the code: rule 13 off, tombstones always dropped, no re-check before the swap, no session split, each source's own range instead of the span, no cursor, trivial move when sources overlap, level targets that don't grow: each makes a test fail

## Open questions

- Whole-session delete without tombstones: done before compaction (PR #31, [DELETE.md](DELETE.md)). With levels, `drop_ranges` looks at every level (PR 4c-1)
- L0 stall threshold: only if benchmarks show L0 piling up
- Sim data namespaces and how their session ids are made (reach goal, DESIGN.md)

## See also

[SSTABLE.md](SSTABLE.md) · [MANIFEST.md](MANIFEST.md) · [RECOVERY.md](RECOVERY.md) · [CONCURRENCY.md](CONCURRENCY.md)
