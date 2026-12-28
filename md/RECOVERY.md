# Crash Recovery

**Status:** Done for PR 3a. Manifest load, cleanup of unlisted files, SSTables, and WAL segment replay are all wired into `Store::open` and tested at every flush crash point. `kill -9` tests and a property test (Dec 28) below.

## Guarantee

<!-- What exactly does the store promise after a crash? -->
- Any put or delete that returned Ok is on disk and comes back after a crash
- A write that never returned Ok (crash before fsync finished) may or may not come back, we never told the caller it succeeded

## Startup steps

<!-- Numbered, in order: manifest, stray files, WAL replay, ... -->
1. Read the manifest (`Manifest::load`). None = new store, but only if there are no `.wal`, `.sst`, or `wal.log` files, otherwise `MissingManifest`
2. Delete everything `obsolete_files` returns: unlisted SSTables and WAL segments, `.tmp` files (crash table in [FLUSH.md](FLUSH.md)). Must run before any new file is created, since file numbers can be handed out again after a crash
3. Open every listed SSTable, its size must match the manifest
4. Replay every listed WAL segment into its own memtable, oldest first (`replay(path)`)
    - Missing WAL: nothing to replay
    - Decode records one at a time
    - Torn tail: stop, truncate the file at the end of the last valid record
    - Corruption in the middle: stop and return a corruption error with the file offset, file left untouched
    - Seqs must strictly increase, a lower or repeated one is `SeqOutOfOrder` corruption
    - Next seq = the higher of the manifest's last seq and the last replayed seq, plus 1
5. Open the newest segment for new writes (`WalWriter::open(path)`), only after replay so new records don't land after a torn tail
6. Flush the older segments' memtables, before taking any write
- All of it is `Store::open`, see [STORE.md](STORE.md)

## Failure scenarios

| Scenario | What's on disk | What recovery does | Data lost? |
|---|---|---|---|
| Crash in the middle of an append | Last record is partly written | decode returns `Ok(None)`, replay truncates it | Only the write that never returned Ok |
| Crash after write, before fsync | Record may or may not be on disk | Replays it if complete, truncates it if torn | Only the write that never returned Ok |
| Bit flip in the middle of the WAL | All bytes there, CRC fails | Stop with `Corruption` (v1) | Records after it are not replayed |
| Corrupted length under the limit at the end | Looks like a torn tail | Treated as a torn tail (known limitation) | The last record |
| fsync or write fails while running | Unknown | Writer marks itself failed, every later append returns `Failed` | Nothing acked is lost, new writes are refused |
| Valid record with a seq that went backwards | All bytes there, CRC passes | Stop with `Corruption { reason: SeqOutOfOrder }` | Records after it are not replayed |
| New WAL file created then crash | File's directory entry may be missing | Parent directory is fsynced on create, so the file survives | None |
| Crash during a flush | Depends on the step, see [FLUSH.md](FLUSH.md) | Unlisted SSTable / segment deleted, listed segments replayed and flushed | None |
| `MANIFEST` deleted by hand | Store files, no manifest | Open fails with `MissingManifest`, nothing deleted | None, but needs a person |
| Live SSTable truncated or replaced | Size differs from the manifest | Open fails with `SstSizeMismatch` | Not by itself, open refuses |

## Why replay is safe

<!-- Idempotency: why is replaying an already-flushed record harmless? -->
- Puts and deletes are idempotent: replaying a record that was already flushed writes the same value again, with the same seq
- decode checks the CRC before trusting the type byte, so a corrupted record is never applied

## Tests

<!-- How will you simulate crashes? Truncation, kill -9, fault injection? -->
- Done: decode at every truncation point returns `Ok(None)` and never panics
- Done: bit flips return `CrcMismatch`, failed writer refuses appends
- Done: replay on real files, cut at every byte offset (records and file length checked), append after a torn tail, corruption offset
- Done: a crash before and after every flush step (flush stopped by hand, store dropped, reopened). Checks the files and manifest at the crash, then that nothing is lost and no garbage is left
- Done (Dec 28): `kill -9` ([tests/kill9.rs](../crates/lsm-kv/tests/kill9.rs)). A child process puts and deletes as fast as it can, flushing (4 KiB memtable) and compacting every 64 operations, and prints each operation once it's acked. The parent sends SIGKILL at 8 different points, opens the store, and checks every key: it holds its last acked value, or the one operation that may have been in flight. Then the store takes writes again. The child is the test binary run again with `LSM_KV_KILL9_DIR` set
  - What it catches: acked data that only sat in the process (a torn WAL write, a buffer not written yet), and recovery bugs (replay skipping records). Checked by breaking both on purpose
  - What it can't: data the OS had but the disk didn't. A kill leaves the page cache alone, only a power cut tests fsync
- Done (Dec 28): a property test ([store/proptests.rs](../crates/lsm-kv/src/store/proptests.rs), proptest). Random sequences of up to 60 operations (put, delete, get, scan, flush, compact, compact_now, reopen, drop a session, bulk load a session, a crash after any flush or compaction step) against a `BTreeMap`. After every operation the whole store must match the model by scan and by get. A refused drop or ingest must change nothing. At the end it reopens, checks again, and every SSTable on disk must be listed. 256 sequences by default, `PROPTEST_CASES=3000` ran clean
  - Checked by breaking the store on purpose: tombstones always dropped, a drop taking a file with other sessions in it, a drop of unflushed data, get ignoring an SSTable tombstone. Each was found and shrunk to a few operations. Frozen memtables are out of its reach (flushes run straight through), the `kill -9` test covers those

## Open questions

- If the last record has all its bytes but fails the CRC, is it a torn tail or corruption?
- Should v2 have a recovery mode setting (like RocksDB's WALRecoveryMode)?

## See also

[WAL.md](WAL.md) · [FLUSH.md](FLUSH.md) · [MANIFEST.md](MANIFEST.md)
