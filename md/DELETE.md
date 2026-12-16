# Delete session

**Status:** Done in PR #31 (Dec 16). The store part is `Store::drop_ranges` (`crates/lsm-kv/src/store/drop_range.rs`, 26 tests). The racing part is `racedata::delete` (`crates/racedata/src/delete.rs`, 14 tests). The command is `crates/racedata/examples/delete.rs`.

## Purpose

- Remove a whole session from the store: a sim session you don't want any more, or an F1 session you imported
- No tombstones: a session is 2-3 MB of chunks, and writing a tombstone for each key would cost as much as the import. Instead the session's files come out of the manifest (RocksDB calls this `DeleteFilesInRange`)
- This works because every import is a bulk load, and a bulk load starts a new file whenever the namespace + session bytes change ([BULK_LOAD.md](BULK_LOAD.md)). So a session's keys sit in files of their own

## Who knows what

| Layer | Knows | Does |
|---|---|---|
| Store (`lsm-kv`) | Key ranges and files, nothing about racing | `drop_ranges(&[(start, end), ...])`: drops every SSTable whose keys all lie inside one range |
| racedata | Which ranges make a session | Builds the ranges, checks the session exists, makes one `drop_ranges` call |
| Command / app | The user | Lists what can be deleted and asks before deleting |

## Store: `drop_ranges`

```rust
let info = store.drop_ranges(&[(start, end), ...])?;   // [start, end): end excluded
// DropInfo { files, bytes }
```

- Several ranges in one call, one manifest save: all or nothing
- Each SSTable is placed against the ranges by its first and last key
    - Inside one range: dropped
    - Outside every range: kept
    - Partly inside (sticks out): the whole call is refused, nothing changes

| Refused with `StoreError::Drop(...)` | When |
|---|---|
| `EmptyRange` | A range with start >= end |
| `Straddles` | A file has keys both inside and outside the ranges. Means the session wasn't in files of its own (e.g. written with puts, or a future compaction mixed sessions) |
| `Unflushed` | A put or delete in the ranges is still in the active or a frozen memtable. A file drop can't remove it |

- Also refused on a closed or failed store (`Closed`, `Failed`), same as any write
- Nothing in the ranges: `Ok` with 0 files, no manifest save

### Steps

Locks: WAL -> Manifest -> State, the same order as everywhere else ([CONCURRENCY.md](CONCURRENCY.md)). The WAL lock is held from the checks to the install, so no put or ingest can land in the ranges in between.

| Step | What | Crash right after it |
|---|---|---|
| Check | Ranges, memtables, place every live file | Nothing changed |
| SaveManifest | New manifest without the dropped files, tmp + rename | The files are on disk but unlisted: deleted at open, the session is gone |
| Install | Remove them from the live list, wake waiters | Same as above |
| DeleteFiles | Delete the files, after the locks are released | Done |

- A failed manifest save fails the store, like a failed flush save. A reopen sorts it out
- A get that already holds a dropped file keeps reading it from its open handle until it finishes (Unix). Windows can't delete an open file: check when Windows support lands (#35)

## racedata: which ranges make a session

`prefix_range(prefix)` is `[prefix, prefix + 1)`, adding 1 like a big number (a last byte of FF carries).

| Delete | Ranges | Exists when |
|---|---|---|
| `delete_sim_session(store, session, driver)` | `0x05`, `0x06`, `0x07` \| session \| driver: telemetry, position, metadata | `0x07` metadata key is there |
| `delete_f1_session(store, session)` | `0x01`, `0x02`, `0x03`, `0x04` \| session: every driver's telemetry, position, driver metadata, and the session | `0x03` session key is there |

- `DeleteError::NotFound` when the metadata key is missing, `DeleteError::Store(...)` for a store refusal
- F1 deletes the whole session, every driver. One driver alone can't be dropped: the session-level keys (`0x03`) are shared, and a whole-session delete is clearer to the user
- After a delete the same session can be imported again

## The command

```
cargo run -p racedata --example delete -- <store dir>                              # list
cargo run -p racedata --example delete -- <store dir> sim <session id> <driver id>
cargo run -p racedata --example delete -- <store dir> f1 <session key>
```

- Shows what goes, then asks to type `yes` (any case). Anything else keeps the data
- F1: warns it's the session for EVERY driver and lists them
- Refuses a path with no store (no `MANIFEST`), instead of making an empty store there. `export` does the same
- In Docker, pipe the answer in: `echo yes | docker compose run --rm -T dev cargo run ...`

## Tests

- Store (`store/drop_range/tests.rs`, 26): one session of three dropped and the others kept, bytes match the files, scans no longer see it, several ranges in one call, a session split over several files, nothing in range, empty store, refusals (sticking out, part of a file, one bad range refuses all, put / delete in the memtable, put in a frozen memtable, empty range, closed and failed store), a put outside the ranges is fine, survives a reopen, reimport, writes keep working, crash after each step, reads still work between save and install, range ends exactly at a file's first / last key
- racedata (`delete/tests.rs`, 14): prefix ranges and the carry, the sim and F1 ranges, delete removes everything and leaves the other source alone, reimport after delete, unknown session is `NotFound`, a store refusal comes back as `DeleteError::Store`
- Checked that the tests can fail: `scripts/mutation-check.sh` on both modules, boundary tests added for the mutations that slipped through

## Open questions

- Compaction (#36) must keep each session in its own files, or `drop_ranges` starts refusing with `Straddles` ([COMPACTION.md](COMPACTION.md))
- Windows: deleting a file a get still has open (#35)
- Deleting one lap: not planned. Would need tombstones, or rewriting the session

## See also

[STORE.md](STORE.md) · [BULK_LOAD.md](BULK_LOAD.md) · [COMPACTION.md](COMPACTION.md) · [MANIFEST.md](MANIFEST.md) · [PRODUCT.md](PRODUCT.md)
