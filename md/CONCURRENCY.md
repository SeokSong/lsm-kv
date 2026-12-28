# Concurrency

**Status:** Built in PR 3b (Nov 13). Every rule below is in `crates/lsm-kv/src/store.rs` and tested, including a check that breaking rule 3 makes the deadlock test fail. The compaction thread was designed Nov 16 and built in PR 4d (Dec 28), see [Compaction](#compaction).

Diagram: [diagrams/threads-and-locks.drawio](diagrams/threads-and-locks.drawio), two pages: a plain-language overview for non-technical readers, and the technical version of this file.

## Threads

- Caller threads: any number, sharing one `Arc<Store>`. Each one calls `put` / `delete` / `get`
- One flush thread, started by `Store::open`, stopped by `close`
- Every `Store` method takes `&self`, `Store: Send + Sync`

## Shared state and locks

| Lock | What's inside | Held during | Taken by |
|---|---|---|---|
| `Mutex<WalState>` | WAL writer (active segment), next seq | A whole put: append, fsync, memtable insert | Writers only |
| `Mutex<Manifest>` | The manifest (live files, next file number, last seq) | Change + `save` (file I/O, a few ms) | Writer at a swap, flush thread |
| `Mutex<State>` + `Condvar` | Active memtable, `frozen: Vec<Arc<Memtable>>`, `sstables: Vec<Arc<SstReader>>`, failed flag, closing flag | Short memory-only steps: insert, lookup, swap | Writers, readers, flush thread |

- Stats (stall count / time, flushes, failed flushes) are atomics, no lock to read them
- The `JoinHandle` of the flush thread sits in a `Mutex<Option<_>>` that only `close` touches

## The problem: where does the manifest go?

Two threads save the manifest:
- The writer at a swap: the new WAL segment must be listed before any put goes into it
- The flush thread after step 1: add the SSTable, drop the old segment

A save is a couple of fsyncs, so whatever lock covers it is held for milliseconds.

| Put the manifest in | What breaks |
|---|---|
| `State` | Every get takes State. Gets would stall on the manifest's fsyncs |
| `WalState` (keeps 2 locks) | Deadlock with backpressure, see below |
| Its own `Mutex<Manifest>` | Works, if the writer waits for queue space before taking it |

### The deadlock

The queue is full (`max_frozen = 1`), the flush thread is writing the frozen memtable to an SSTable, and a put needs to swap.

If the writer takes the manifest lock (or the manifest lives under the WAL lock) **before** it waits:

```
writer                                   flush thread
------                                   ------------
lock WAL
lock Manifest       <- too early
queue full -> wait for a free slot       ...writing SSTable (step 1)...
   (sleeping, still holds Manifest)      step 2: lock Manifest -> BLOCKED
   waiting for flush thread              waiting for writer
```

- The writer waits for the flush thread to free a slot
- The flush thread waits for the writer to release the manifest lock
- Neither moves. The store hangs forever, no error, no crash

### The fix: wait first, then take the manifest lock

```
writer                                   flush thread
------                                   ------------
lock WAL
lock State: queue full -> condvar wait   ...writing SSTable (step 1)...
   (sleeping, holds only WAL,            step 2: lock Manifest (free) -> save -> unlock
    the wait released State)             step 3: delete old WAL segment
                                         step 4: lock State -> remove frozen memtable,
                                                 add SstReader -> notify_all -> unlock
wakes up holding State, slot is free
unlock State
lock Manifest -> new segment listed, save -> unlock
lock State -> active memtable into frozen queue -> unlock
append to WAL (fsync), lock State -> insert -> unlock
unlock WAL
```

- While the writer sleeps it holds only the WAL lock, and the flush thread never takes the WAL lock
- So the flush thread can always finish steps 2-4, free the slot, and wake the writer
- `Condvar::wait` releases the State lock while sleeping and takes it back on wake, so readers and the flush thread keep using State
- Holding the WAL lock while asleep is on purpose: other writers queue behind it (they'd wait for a slot anyway), and puts stay in the same order in the WAL and the memtable

### Why this is enough

A deadlock needs all four of these at once (Coffman conditions). Breaking any one prevents it:

| Condition | Here |
|---|---|
| Mutual exclusion | Kept: these are mutexes |
| Hold and wait | Broken for the flush thread's locks: a writer only holds the WAL lock while it waits, and nobody waiting for the writer needs it |
| No preemption | Kept: a lock can't be taken away |
| Circular wait | Broken: every thread takes locks in the same order, WAL -> Manifest -> State |

## The rules

Every change to the Store's threading must follow these. A review that breaks one is a bug.

1. **Lock order is WAL -> Manifest -> State.** Skipping one is fine (a reader takes only State). Taking them backwards is never fine, e.g. never lock Manifest while holding State
2. **The flush thread never takes the WAL lock.** That's what makes rule 3 safe
3. **Never wait for the flush thread while holding Manifest or State.** The only lock allowed while waiting for queue space is WAL. The wait is `Condvar::wait` on State, which releases State while sleeping
4. **No file I/O under the State lock.** Memory only: insert, lookup, clone `Arc`s, swap lists. fsyncs, SSTable reads, manifest saves, deletes all happen outside it
5. **Readers never take WAL or Manifest.** A get locks State, looks in the active memtable, copies the value out, clones the frozen and SSTable `Arc`s, unlocks, then searches frozen memtables and SSTables with no lock held
6. **Wait in a loop.** `while queue_full && !failed && !closing { wait }`. A condvar can wake up with nothing changed (spurious wakeup), and another writer may have taken the slot first
7. **Every waiter has a way out.** When the store is marked failed or starts closing, `notify_all`. A waiting put wakes, sees the flag, and returns `Failed` / `Closed` instead of waiting forever for a flush that will never come
8. **Hold the WAL lock across append and memtable insert.** Not about deadlock, about correctness: two puts to the same key land in the WAL and the memtable in the same order, so replay rebuilds the winner readers saw
9. **Join the flush thread with no lock held.** `close` sets the closing flag under State, `notify_all`, unlocks, then joins. Joining while holding State would block the flush thread's step 4 and hang `close`
10. **A poisoned lock means the store is failed.** If a thread panics while holding a lock, the next `lock()` returns a poison error. Treat it as `Failed` instead of `unwrap()` panicking every other thread

## Lock sequence per operation

| Operation | Sequence |
|---|---|
| get | State (lookup active, clone `Arc`s) -> unlock -> search frozen + SSTables, no lock |
| put, no swap | WAL -> append + fsync -> State (insert) -> unlock State -> unlock WAL |
| put, swap | WAL -> State (wait while full, rule 6) -> unlock State -> Manifest (new segment, save) -> unlock -> State (swap) -> unlock -> append + fsync -> State (insert) -> unlock -> unlock WAL |
| flush thread, one memtable | State (oldest frozen `Arc` that isn't waiting out a retry) -> unlock -> Manifest (new file number) -> unlock -> write + open SSTable, no lock -> Manifest (change a copy, save, keep it) -> unlock -> delete segment, no lock -> State (swap in reader, `notify_all`) -> unlock |
| flush fails | State (count the attempt, set its retry time) -> unlock. Nothing ready: condvar `wait_timeout` until the first retry is due, State released while waiting. After max attempts, or any manifest save failure: State (failed = true, `notify_all`) |
| close | State (closing = true, `notify_all`) -> unlock -> join flush thread, no lock |
| bulk load ([BULK_LOAD.md](BULK_LOAD.md)) | begin: WAL (reserve a seq) -> unlock. put: no lock (Manifest for a moment per new file number). commit: write + open files, no lock -> WAL, held to the end -> State (overlap check) -> unlock -> Manifest (change a copy, save) -> unlock -> State (insert files, `notify_all`) -> unlock -> unlock WAL |

- In every row the locks go WAL -> Manifest -> State, and no row holds two of them while doing I/O or sleeping

## Overview diagram

```
 THREADS                                        LOCKS (always taken top to bottom)

 caller threads (any number)
   put / delete ─────────────────────────────►  ┌────────────────────────────────┐
                                                │ 1. WAL lock                    │  held for a whole put:
                                                │    WAL writer, next seq        │  append + fsync + insert
                                                └───────────────┬────────────────┘
                                                                │ only at a swap
   put (swap) ───────────────────────────────►  ┌───────────────▼────────────────┐
                                                │ 2. Manifest lock               │  held during a save
 flush thread ───────────────────────────────►  │    live files, levels,         │  (a few ms of fsyncs)
   list new SSTable, drop old WAL segment       │    next file number, last seq  │
                                                │                                │
 compaction thread ──────────────────────────►  │                                │
   add outputs, remove inputs                   └───────────────┬────────────────┘
                                                                │
   put / delete / get ───────────────────────►  ┌───────────────▼────────────────┐
 flush thread ───────────────────────────────►  │ 3. State lock + Condvar        │  memory only, short:
   take frozen memtable, install SSTable        │    active memtable,            │  insert, lookup,
 compaction thread ──────────────────────────►  │    frozen queue,               │  swap lists,
   pick inputs, swap the SSTable lists          │    SSTables by level           │  never file I/O
                                                └────────────────────────────────┘

 no lock held: writing SSTables, reading SSTables, reading frozen memtables, deleting files

 waits (all on the one Condvar, which releases State while asleep):
   put               waits for a free frozen slot       woken by the flush thread
   flush thread      waits for a frozen memtable        woken by a put that swapped
   compaction thread waits for "L0 or a level too big"  woken by the flush thread, and by close
```

## Compaction

Built Dec 27 (PR 4c): `compact_once` / `compact_now`. Its own thread came in PR 4d (Dec 28), started by `open` when `compaction.auto` is on (the default). Compaction itself (levels, merge, output splitting) is in [COMPACTION.md](COMPACTION.md).

- One compaction at a time: the compaction lock (`Inner::compaction`, it also holds the per-level pick cursor) is held for a whole `compact_once`. Taken before Manifest and State, never with WAL, nothing else takes it
- Outputs are written with no lock held, so a `drop_ranges` or an ingest can run meanwhile. Both now do their checks while holding Manifest (WAL -> Manifest -> State), and compaction swaps under Manifest too. Right before its save, compaction checks under Manifest that every input is still listed and that nothing new in the output level overlaps its outputs. If not, it deletes its outputs and picks again (at most 3 times): a drop is never undone, an ingest never makes a level overlap
- The swap holds Manifest through the State change, so nobody checks against a manifest that's ahead of the live lists

- Its own thread, not the flush thread: a long compaction on the flush thread would block flushes, fill the frozen queue, and stall puts
- Locks it takes: State (pick inputs, swap the SSTable lists) and Manifest (add outputs, remove inputs, save). Never WAL

| Step | Lock |
|---|---|
| Pick inputs: L0 has 4+ files, or a level is over its size target | State |
| Merge inputs, write + fsync output SSTables, open them | None |
| Change a copy of the manifest (outputs in, inputs out), save, keep it | Manifest |
| Swap the SSTable lists, `notify_all` | State |
| Delete the input files | None. A get still reading one holds its `Arc`, and an unlinked open file stays readable on Linux and macOS |

Rules for compaction (they hold for the thread and for `compact_once` called by hand):

11. **The compaction thread never takes the WAL lock.** Same reason as rule 2: a put waiting for queue space holds WAL, so nothing it waits on may need WAL
12. **Nobody waits for the compaction thread.** Puts and the flush thread never wait on it, so a slow compaction can't stall writes. If an L0 stall (too many L0 files) is added later, it's a wait on State like the queue wait, and gets rules 3, 6, 7
13. **L0 -> L1 never takes an L0 file newer than the oldest frozen memtable still waiting to flush, and always takes every older L0 file that overlaps it.** Otherwise a retried, older memtable could land in L0 after newer data moved to L1, and a get (L0 before L1) would return the older value

The thread (PR 4d):

- `Store` keeps its `JoinHandle` next to the flush thread's. The thread holds its own `Arc<Inner>`, like the flush thread
- It sleeps on the one State condvar until a level needs compaction, the same check `pick` makes, under State. The flush thread's `notify_all` after installing an L0 file wakes it, so no new L0 file is missed. Then it runs `compact_once`, and again until no level needs it
- It takes no lock while it sleeps, and only the compaction lock, Manifest and State while it works, in that order. Never WAL (rule 11)
- `compact_once` by hand still works: it takes the compaction lock, so it waits for a running background compaction or the thread waits for it
- A failed compaction changes nothing (outputs deleted, inputs still listed). Tried again after 100 then 200 ms. After `max_attempts` failures in a row it pauses until the next flush, so a full disk doesn't spin. Counted in `StoreStats::failed_compaction_attempts`. A failed manifest save still fails the store, same as for a flush
- `close` sets closing and wakes it. A compaction already running finishes, then the thread stops, and `close` joins it with no lock held (rule 9)

How long rule 13 can hold compaction back:

| | Worst case |
|---|---|
| With `max_frozen = 1` (default) | Never: nothing can flush ahead of a failed memtable |
| L0 files held back | `max_frozen - 1` |
| For how long | One retry window, ~0.7 s (100 + 200 + 400 ms), then it flushes or the store is marked failed |
| Other compactions (L1 -> L2 and deeper) | Not affected |

- Failures don't add up: each frozen memtable is resolved (flushed, or the store fails) within `max_attempts`, before a later failure can stack on it

## How it's built

- `Store { inner: Arc<Inner>, flush_thread: Mutex<Option<JoinHandle>> }`. The flush thread gets its own `Arc<Inner>`
- `Inner` holds `wal: Mutex<WalState>`, `manifest: Mutex<Manifest>`, `state: Mutex<State>`, one `Condvar` (`state_changed`), and the stats as atomics
- One condvar for every wait: puts waiting for a slot, the flush thread waiting for work. Every change to the queue, failed, or closing does `notify_all`
- Retries don't move a memtable to the back of the queue. Each slot gets a `retry_at` time and the flush thread takes the oldest slot that's due. Same effect (newer memtables flush meanwhile), but the queue stays in age order, so a get can search it newest first without sorting
- The manifest is changed on a copy and only kept once `save` worked. A failed save never leaves the in-memory manifest ahead of the one on disk
- A failed manifest save is never retried: it's unknown whether the new manifest reached the disk (the rename may have worked and the directory fsync failed). Deleting the SSTable for a retry could delete a file the on-disk manifest lists. Only SSTable write failures are retried
- The SSTable is opened right after it's written (step 1), before the manifest lists it, so a bad file is still a retryable failure

## Tests

In `crates/lsm-kv/src/store/tests.rs`. Everything that could hang runs under `within(seconds, ...)`, so a deadlock fails the test instead of freezing CI.

| Test | Proves |
|---|---|
| `store_is_send_and_sync` | `Arc<Store>` can go to other threads (compile time) |
| `flush_runs_in_the_background` | The swapping put returns right away, the frozen memtable is readable until the flush finishes |
| `put_waits_while_the_queue_is_full_and_reads_keep_going` | Backpressure: put waits (and the stall is counted), reads don't wait behind it, the put goes through once the flush frees the slot |
| `waiting_put_wakes_up_when_the_store_fails` | Rule 7: a waiting put returns `Failed` instead of waiting forever |
| `waiting_put_wakes_up_on_close` | Rule 7: a waiting put returns `Closed` |
| `close_finishes_queued_flushes_and_refuses_writes` | close flushes the queue, later puts get `Closed`, close twice is fine |
| `failed_flush_is_retried` / `store_fails_after_max_flush_attempts` | Retries clean up after themselves, the store fails after `max_attempts`, close returns the error |
| `out_of_order_flush_still_reads_the_newest_value` | A retried memtable flushes after a newer one, gets still return the newest value (seq order, not file order) |
| `many_threads_put_and_get_at_once` | 4 writers + 2 readers with constant swaps, stalls, and flushes, every key right after and after reopen |
| `dropping_the_last_arc_stops_the_flush_thread` | Drop runs close, no hang |
| `puts_and_flushes_never_wait_for_the_compaction_thread` | Rule 12: with a compaction stuck before its swap, puts and flushes still go through |
| `close_lets_the_running_compaction_finish` / `close_stops_an_idle_thread` | close waits for the compaction it's in, an idle thread stops right away |
| `after_max_attempts_the_thread_waits_for_the_next_flush` | No 4th try while paused, the next flush resumes it |

- Test hooks (`cfg(test)` only): pause the flush thread before it writes an SSTable, make the next N SSTable writes fail, `retry_now` makes every waiting retry due at once
- Never make a test's outcome depend on a timer racing real work. `out_of_order_flush_still_reads_the_newest_value` assumed the next memtable would swap out within a 300 ms retry backoff, and failed once on a CI runner (Nov 16). Now the backoff is 10 minutes and the test releases the retry with `retry_now` after the newer memtable flushed. Timeouts as a deadlock guard (`within`) are fine: they only decide pass or fail when something hangs
- `scripts/repeat-tests.sh 50` runs the suite 50 times to catch flaky tests (0 of 50 failed after the fix)
- Ran the store tests 25 times in a row: no failures, no hangs
- Checked the deadlock test can fail: holding the manifest lock while waiting for queue space (breaking rule 3) deadlocks the store, and `put_waits_while_the_queue_is_full_and_reads_keep_going` fails after 5 s with "put never woke up"

## Open questions

- `RwLock<State>` vs `Mutex<State>`: Mutex first, benchmark with 1 / 2 / 4 / 8 reader threads (see [BENCHMARKS.md](BENCHMARKS.md)). `Condvar` only works with `Mutex`, so the queue wait would need its own `Mutex` + `Condvar`, and the rules above must still hold
- Group commit (week 6): writers waiting on the WAL lock could share one fsync. Changes who holds the WAL lock during the fsync, recheck rules 3 and 8

## See also

[FLUSH.md](FLUSH.md) · [MANIFEST.md](MANIFEST.md) · [STORE.md](STORE.md) · [COMPACTION.md](COMPACTION.md)
