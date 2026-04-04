# Brief: Replace SQLite with redb Cache Backend (R7)

## Problem

The on-disk facts cache uses SQLite (`rusqlite` with WAL mode) to store ~70K entries totalling ~53MB. On every `filescope` invocation, **all** entries are loaded into an in-memory `HashMap` via a `SELECT *` scan. After open, SQLite is never queried again until `flush`.

Measured preload cost: **~205ms** on personio-web (53MB DB, 70K rows). Memory: **~53MB** resident always, regardless of how many entries are actually accessed.

SQLite provides SQL queries, B-tree indexes, row-level ACID, concurrent writers, and partial reads. We use **none** of these.

## Design

Replace `SqliteFactsCache` with `RedbFactsCache` using [redb](https://github.com/cberner/redb) — a pure-Rust embedded KV store already identified as the target backend in `docs/tech-strategy.md`.

### Why redb

- **Demand-paged reads** — pages are read from disk only when accessed, not preloaded. Memory proportional to working set, not total cache size.
- **MVCC concurrent readers** — `Database` is `Send + Sync`. Multiple rayon threads can `begin_read()` simultaneously without locking.
- **Incremental writes** — COW B-tree means flushing 3 new entries writes only the modified pages, not the entire 39MB. Scales to 500K+ files.
- **Pure Rust** — drops the `rusqlite` C compilation dep (~15s build time saved).
- **Crash-safe** — checksummed (XXH3-128) pages with single-fsync commit.

### Storage layout

Two redb tables:

```rust
const FACTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("facts");
// Key: root-relative path
// Value: [8 bytes hash] ++ [postcard-serialized CachedFileFact]

const META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("meta");
// Keys: "schema_version", "head_rev"
```

The value in `FACTS_TABLE` prefixes the 8-byte content hash before the postcard blob. This allows `get_by_content` to compare the hash without deserializing the fact.

### Open

`redb::Database::open(path)` — near-instant (~1ms). No preload. The database file is opened and the B-tree root is read. Individual entries are read on demand during the parallel phase via `begin_read()`.

On open, read `schema_version` from the meta table. If it differs from the expected version, clear the facts table.

### Read (parallel phase)

Each rayon worker calls `db.begin_read()` → `txn.open_table(FACTS_TABLE)` → `table.get(path)`. The `AccessGuard` borrows data from redb's internal page cache — no extra copy. Deserialization happens on the borrowed slice.

- **Tier 1** (`get_by_path`): read value, skip hash check, deserialize postcard from `value[8..]`
- **Tier 2** (`get_by_content`): read value, compare `value[..8]` with provided hash, deserialize on match

### Flush

Single write transaction: insert all pending entries, update `head_rev` in meta table, commit (one fsync). redb's COW B-tree only writes modified pages.

### Expected performance

| Metric | SQLite (current) | redb |
|--------|-----------------|------|
| Open/preload | ~205ms | ~1ms |
| Memory (70K files, 3 changed) | ~53MB always | ~2-5MB (accessed pages only) |
| Memory (500K files) | ~400MB always | ~10-20MB typical |
| Per-read (warm page cache) | ~0ns (HashMap) | sub-µs (B-tree in page cache) |
| Flush (3 new entries) | ~30ms (transaction) | ~5ms (COW pages only) |
| On-disk size | 53MB | ~60-70MB (checksums + COW overhead) |
| Build time delta | +15s (C compilation) | +0s (pure Rust) |

The tradeoff: redb files are ~20-30% larger on disk due to page checksums and COW allocation overhead. This is negligible at current scale.

## Scope

- Add `redb` dependency to `crates/store/Cargo.toml`
- Implement `RedbFactsCache` in `crates/store/src/redb_cache.rs`
- Switch CLI from `SqliteFactsCache` to `RedbFactsCache`
- Remove `rusqlite` dependency and `sqlite.rs`
- Cache file path: `.filescope/cache.redb`

## Out of scope

- Resolver cache storage in redb (R6 — separate plan)
- Cache compaction / GC
- Cache dump CLI command
- Other R1-R5 optimizations
