# Config

**Status:** Done for the memtable, SSTable, and flush settings (12 tests). New settings get added as each component needs them.

## Purpose

- Tuning settings live in TOML files so benchmarks can change them without recompiling
- Format constants stay in code: `MAX_KEY_LEN`, `MAX_VALUE_LEN`, `HEADER_LEN`, type bytes
    - They define the on-disk format, changing them makes existing files unreadable
    - The compile-time asserts depend on them

| | Examples | Where |
|---|---|---|
| Format constants | key/value limits, WAL header layout, type bytes | Code (`crates/lsm-kv/src/wal/codec.rs`) |
| Tuning settings | memtable flush threshold, max frozen memtables | `config/*.toml` |

## Why TOML

- Rust ecosystem standard (Cargo uses it), maintained `toml` crate
- `serde_yaml` was archived by its author in 2024, YAML would mean depending on a fork

## Files

| File | Use |
|---|---|
| `crates/lsm-kv/config/default.toml` | Defaults, a test checks it matches `Config::default()` in code |
| `crates/lsm-kv/config/memtable-16mb.toml` | Benchmark profile: 16 MiB flush threshold |
| `crates/lsm-kv/config/memtable-64mb.toml` | Benchmark profile: 64 MiB flush threshold |

- A profile only lists what it changes, every missing setting keeps its default
- An empty file is all defaults

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `memtable.flush_threshold_bytes` | 33,554,432 (32 MiB) | Flush once the memtable's key + value bytes reach this. One flush ~ one SSTable |
| `memtable.max_frozen` | 1 | Frozen memtables allowed to wait for the background flush before put has to wait |
| `sstable.block_size_bytes` | 16,384 (16 KiB) | Soft target: a block is closed once it reaches this, a bigger value gets a block to itself |
| `sstable.restart_interval` | 16 | Every Nth entry in a block stores its full key (prefix compression restart point) |
| `sstable.bloom_bits_per_key` | 6 | Bloom filter bits per key, ~5-6% false positives. 10 is ~1%. 0 turns the filter off |
| `sstable.target_file_bytes` | 33,554,432 (32 MiB) | Bulk load and compaction start a new file once one reaches this many key + value bytes |
| `sstable.split_prefix_len` | 5 | Bulk load and compaction start a new file whenever the first N key bytes change. 5 = namespace + session, so each session gets its own files. 0 turns it off |
| `flush.max_attempts` | 3 | Tries per frozen memtable before the store is marked failed (reads keep working) |
| `flush.retry_backoff_ms` | 100 | Wait before the 2nd try, doubles after each failure: 100, 200, 400 ms |
| `compaction.l0_trigger` | 4 | L0 -> L1 once L0 has this many files |
| `compaction.level1_bytes` | 335,544,320 (320 MiB) | L1's size target, 10 full-size files. A level over its target is compacted into the next |
| `compaction.level_ratio` | 10 | Each level's target is this many times the one above: L2 3.2 GiB, L3 32 GiB, ... At least 2 |
| `compaction.auto` | true | Compact on a background thread whenever a level needs it. `false`: only `compact_once` / `compact_now` compact (tests, the write-amplification example) |
| `compaction.max_attempts` | 3 | Failed background compactions in a row before the thread pauses until the next flush. A failed compaction changes nothing. At least 1 |
| `compaction.retry_backoff_ms` | 100 | Wait before the 2nd try, doubles after each failure: 100, 200 ms |

- Later: fsync policy (every write / group commit / periodic)

## Errors

- `ConfigError::Io`: file can't be read
- `ConfigError::Parse`: bad TOML or an unknown setting
    - Unknown settings are rejected (`deny_unknown_fields`) so a typo fails loudly instead of silently running with the default
- `ConfigError::Invalid { field, reason }`
    - `flush_threshold_bytes` = 0
    - `max_frozen` = 0, the first flush could never start
    - `sstable.block_size_bytes` = 0, `sstable.restart_interval` = 0, `sstable.target_file_bytes` = 0

## Interface

- `Config::default() -> Config`
- `Config::load(path: &Path) -> Result<Config, ConfigError>`
- `Config::from_toml_str(text: &str) -> Result<Config, ConfigError>`
- `config.memtable.*`, `config.sstable.*`

## Tests

- `crates/lsm-kv/src/config/tests.rs`: 12 tests, done
    - Default values
    - `crates/lsm-kv/config/default.toml` matches the code defaults
    - Profiles only override what they set
    - Empty file is all defaults
    - Unknown setting is rejected
    - Zero flush threshold and zero max frozen are rejected
    - Zero block size and zero restart interval are rejected, zero bloom bits is allowed (filter off)
    - Missing file is an Io error
    - Zero flush attempts is rejected

## See also

[MEMTABLE.md](MEMTABLE.md) · [BENCHMARKS.md](BENCHMARKS.md)
