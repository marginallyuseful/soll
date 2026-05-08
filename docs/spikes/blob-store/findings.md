# Spike: avoid redb exclusive locks for the blob store

**Date:** 2026-05-08
**Worktree:** `.claude/worktrees/avoid-redb-locks`
**Spike code:** `/tmp/soll-blob-spike/` (out of tree, throwaway)

## Question

Can we replace `RedbBlobStore` with a layout that lets multiple processes read in parallel and write in parallel, eliminating the `DatabaseAlreadyOpen` deopt path that today drops a second concurrent `soll` invocation back to a no-cache cold rebuild?

## Confirmed root cause

`redb-2.6.3/src/tree_store/page_store/file_backend/unix.rs:37` calls `flock(LOCK_EX | LOCK_NB)` on every open — **read or write**. There is no shared-lock or read-only path. A second process opening the same `blobs.redb` while another holds it gets `DatabaseAlreadyOpen`. In our code, `RedbBlobStore::open` swallows that into `None`, which propagates to `GitCache::open` returning `None`, which makes `cli/graph_builder.rs:279` and `napi/graph_api.rs:148` build the pipeline with `git_cache: None` — i.e. no blob lookups, no manifest reads, no manifest writes, no oid snapshot. Full cold reparse.

Verified with a 30-line spike (`/tmp/redb-spike`):

```
--- concurrent read attempt ---
OPEN FAILED: Database already open. Cannot acquire lock.
--- concurrent write attempt ---
panicked at spike.rs: create: DatabaseAlreadyOpen
```

## Hypotheses tested in the prototype

The spike at `/tmp/soll-blob-spike/` builds two candidate stores and stress-tests both with multi-process load.

### Hypothesis 1: loose-only (one file per blob)

Layout `<root>/<aa>/<full-hex>` mirroring `.git/objects/`. Atomic temp + rename per write. No lock anywhere.

**Multi-process correctness:** ✅ verified via `concurrency::driver` (4 distinct-key writers + 4 same-key writers + 4 readers, 1500 ms): zero child failures, all 1100 keys present, no garbled bytes, no `DatabaseAlreadyOpen`.

**Performance — fatal regression:**

| metric | redb (today) | loose | ratio |
|---|---:|---:|---:|
| bulk write 5 000 blobs (atomic) | 14 ms (single txn) | **2 308 ms** | 165× slower |
| bulk write 5 000 (no atomicity) | — | 1 791 ms | — |
| warm random read (per get) | 211 ns | 72 µs | 343× slower |
| warm random read (5 000 ops) | 10.5 ms | 363 ms | — |

macOS APFS `open()` + `rename()` cost dominates. Even direct `fs::write` (no atomicity) takes 358 µs/file. **Loose-only is a non-starter at our scale.**

**Verdict: rejected as the primary representation.** A "first run flushing 5k entries takes 2.3 s" regression is unshippable.

### Hypothesis 2: segment store (LSM-shaped)

Layout `<root>/packs/<seq>-<session>.seg`. Each session writes ALL its new blobs to one immutable segment file with an inline `[key → offset]` table. Reads union across all visible segments via mmap. `get_with_retry` re-scans `packs/` on miss (git's `reprepare_packed_git()` pattern).

**Multi-process correctness:** ✅ verified via `seg-concurrency::driver`: 4+4 writers, 4 readers, 1500 ms. All 1000 distinct + 100 overlap keys land, 8 segments on disk (one per writer process, exactly as expected), readers achieved ~16 M reads each with **zero misses** — the reprepare-on-miss path correctly picked up new segments as they appeared.

**Performance — beats redb:**

| metric | redb | SegmentStore | speedup |
|---|---:|---:|---:|
| put (in-memory buffer) | n/a | 140 ns/op | — |
| flush (single segment, 5 000 entries) | 14 ms | **2.7 ms** | **5.2×** |
| warm get (per op) | 211 ns | **53 ns** | **4.0×** |
| open + index build | (always-on) | 341 µs | — |
| cold get (after reopen) | 211 ns | 42 ns | — |

The mmap'd index lookup is faster than redb's B-tree descent. The single sequential write is faster than redb's commit. And it's multi-process safe by construction.

**Verdict: leading candidate.**

## Why segment-per-session works concurrently (the core insight)

1. **Filename is unique per session.** `<seq>-<session_id>.seg` — two processes flushing simultaneously cannot collide.
2. **Atomic rename in.** Readers either see the segment fully or not at all.
3. **Same-key idempotency without coordination.** If two processes write the same content_hash, both copies live in different segments. Reads find one of them; bytes are deterministic so it doesn't matter which. Compaction dedupes later.
4. **Reprepare-on-miss handles staleness.** A reader holding an old segment list, missing a key, re-scans `packs/`, picks up the new segment, retries — exactly git's mechanism.
5. **Compaction is the only locked operation.** Holds an advisory `flock` on `packs/.compact.lock`, reads N segments, writes one merged segment, renames in, unlinks the absorbed segments. No reader or writer is blocked during compaction except other compactors.

This is git's pack-only model with the loose tier collapsed into "a segment of one."

## gix building blocks: how much can we reuse?

Probed each candidate in `src/bin/gix_eval.rs`:

| crate | usable for our case? | notes |
|---|---|---|
| `gix-tempfile` (with `signals` feature) | ✅ works | atexit-aware tempfile + `persist()`. Hardens our atomic write against panics/SIGINT. Adds ~30 transitive deps. |
| `gix-lock` | ✅ works | marker-lock (`<resource>.lock` sentinel) for the compactor. ~5 extra deps on top of gix-tempfile. |
| `gix-hash` | ❌ wrong shape | `ObjectId` is 20 or 32 bytes; we use 8. Zero-padding works mechanically but discards the size win and adds nothing. |
| `gix-object` | ❌ wrong shape | parses git's `<type> <size>\0<bytes>` framing and concrete object kinds (commit/tree/blob/tag). Our payload is `postcard(CachedFileFact)`. Forcing it through gix-object means wrapping in a fake `Blob` — pure overhead. |
| `gix-pack` | ❌ wrong shape | git pack format (deflate, optional delta-chained, 20/32-byte keys). To reuse we'd shoehorn 8-byte keys into ObjectIds, wrap payloads as fake blobs, and accept deflate where we'd prefer zstd or no compression. **+137 transitive deps** for an inscrutable result. |
| `gix-odb` | ❌ wrong shape | composes gix-pack + gix-object + alternates. Same shape mismatch, even more deps. |

**Dep cost summary:**

| feature set | transitive crates |
|---|---:|
| pure std (`tempfile` + `memmap2` + `rustc-hash` + `xxhash-rust`) | 51 |
| + `gix-tempfile` + `gix-lock` | 115 (+64) |
| + full `gix-pack` + `gix-odb` | 252 (+201) |

### Recommendation on gix

- **`gix-tempfile`** *might* be worth it for hardened atomic writes — it handles atexit cleanup via a signal handler, which protects against orphaned `.tmp` files when `soll` is killed mid-flush. Cost: 64 extra crates. Plain `tempfile` doesn't auto-clean orphans across sessions (we'd need a startup sweep). Verdict: **probably skip in Phase 1**; periodic startup sweep of `*.tmp` is 5 lines. Reconsider if signal-safety becomes a real concern.
- **`gix-lock`** equivalent is ~30 lines of `flock(LOCK_EX | LOCK_NB)` on a sentinel file. We already have similar code patterns in `crates/git-odb/`. Verdict: **vendor**.
- **`gix-pack`/`gix-odb`** require us to fight the API shape — keys, payload framing, delta semantics, hash size all wrong. The pack format we want (8-byte keys, raw or zstd payloads, no deltas) is meaningfully simpler than git's. Verdict: **don't depend; vendor a 200-line segment format**, mirroring the precedent set by `crates/git-odb/` (we already chose "minimal vendored pack reader" for git-side reads).

The spike's `src/segment.rs` is **187 lines** including docblocks, error handling, and the `get_with_retry` reprepare path. That's the baseline implementation cost.

## Boundary and shape proposal

If we proceed, the production-ready store has this shape:

```rust
pub struct SegmentStore {
    root: PathBuf,
    segments: RwLock<Vec<Arc<Segment>>>,   // RwLock so reads don't serialise
    pending: Mutex<Vec<(Key, Vec<u8>)>>,   // in-memory write buffer
    session_id: u64,
}

impl BlobCache for SegmentStore {
    fn get(&self, k: &Key) -> Option<CachedFileFact> { ... }   // mmap probe
    fn put(&self, fact: &CachedFileFact)             { ... }    // buffer
    fn flush(&self) -> Result<(), String>             { ... }   // one new .seg
}
```

Key design choices to settle in the plan phase:

1. **`RwLock<Vec<Arc<Segment>>>` for the segment list** so concurrent reads don't serialise on a `Mutex`. Holding an `Arc<Segment>` lets a slow reader keep its mmap valid even if compaction publishes a new list.
2. **Reprepare debounce.** A miss triggers `reprepare_packed_git`-style rescan; we should cap rescans (e.g. once per `flush` interval) to avoid pathological per-miss filesystem walks when a key genuinely doesn't exist.
3. **Compaction trigger.** `gc.auto`-shaped: after flush, if `segment_count > N` (e.g. 16), spawn a background compactor that takes `packs/.compact.lock` (advisory `flock`) and merges. Falls back to "next session does it" if the lock is held.
4. **Compaction safety vs running readers.** A reader holds `Arc<Segment>` keeping the old mmap alive even after `unlink` (POSIX semantics). On Windows, `unlink` of a mapped file fails — we'd need to defer deletion until the reader releases or use a "to_delete" sidecar list. Defer to plan phase.
5. **Format versioning.** Segment files carry `magic + version`. Future format bumps are handled by ignoring incompatible versions (treat as cache miss) — same posture as `read_manifest` today.
6. **Migration.** `blobs.redb` is in `.git/soll/` (gitignored). New code creates `packs/`; old `blobs.redb` is left behind to age out. No schema migration drama.
7. **Fsync posture.** None by default, matching git's `core.fsync=loose-object,pack` opt-in posture. Cache loss on crash → cold rebuild from source. Acceptable.

## Open questions for the plan phase

1. **Single segment per process or batched?** Today's redb `pending` Vec already accumulates per-process. We adopt that as-is: one segment per `flush()` call, typically once per process lifetime. Should we ever flush mid-session (e.g. for very long-running processes like watchers)? Probably not in v1.
2. **Index format.** Inline (current spike) vs sidecar `.idx` (git-style). Inline is simpler and means atomic publication is one rename. Sidecar lets readers skip payload bytes when only metadata is needed. Lean inline.
3. **Compression.** `postcard(CachedFileFact)` is already compact. zstd at level 1 saves ~30–50 % at ~5 µs/blob CPU cost. Bench in plan phase before deciding.
4. **Segment file count growth on small workspaces.** A developer running `soll` 100 times produces 100 segments. Lookup is O(P) with a tiny constant (FxHashMap probe per pack); the merged in-memory hashmap means runtime is O(1). But disk inode count grows. Compaction trigger handles this — what's the right N?
5. **Readers in long-lived processes (napi, IDE).** `SollInner` holds the store across rebuilds. If a CLI process flushes a new segment, the napi reader needs `get_with_retry` (reprepare) to find it. Should reprepare also run on `flush()` from inside the same process (yes — already does in the spike), and on some external trigger from outside? A `watchman`-driven invalidation might fit but isn't required for correctness.
6. **What about `keys_not_in` / `delete_keys` / `count` (used by GC)?** All trivially available on the merged in-memory index. No design issue.

## Risks

1. **Windows `unlink` of mapped files.** Compaction-deletes-old-segment may fail if a reader still has the file mmap'd. Need a "scheduled delete" path on Windows, or to wait for readers to release (which we can't observe across processes). Mitigation candidates:
   - Mark-and-sweep: rename old segments to `*.unreachable`, sweep on startup of any process if no other process holds them open (hard to detect cross-process).
   - Use `FILE_FLAG_DELETE_ON_CLOSE` semantics. Complicates portability.
   - Accept that on Windows, compaction may leave temporarily-undeleted files.
2. **Filesystem assumption: atomic `rename(2)`.** All POSIX FS guarantee this; Windows `MoveFileEx(MOVEFILE_REPLACE_EXISTING)` does too. SMB/NFS can be flaky — but `.git/` itself relies on this so we inherit git's compatibility envelope.
3. **Spike numbers are macOS APFS only.** Linux ext4 numbers will differ — likely better for both loose and segment, but the *ratio* (segment vs redb vs loose) we should re-benchmark on a Linux runner. Worth doing inside `cargo bench` once the production crate exists.

## What the spike does NOT cover

The original benchmarks measured the **hot path**: single-flush write phase followed by random warm reads, plus a multi-process correctness stress. Real production usage has more shapes; here are the ones we extended the benches to cover, and the ones we couldn't.

### Measured in extended benches

**Segment-count scaling** (relevant for long-lived watchers / napi sessions that accumulate segments without compaction):

| segments | total entries | open + index build | warm get × 10k |
|---:|---:|---:|---:|
| 1   | 5 000 |   358 µs |   822 µs (~82 ns/op) |
| 16  | 4 992 |   977 µs |   802 µs |
| 64  | 4 992 | 3.16 ms  | 1.47 ms (~150 ns/op) |
| 256 | 4 864 | **14.3 ms** | **3.80 ms (~380 ns/op)** |

**At 256 uncompacted segments, redb wins on warm `get`** (211 ns vs 380 ns). Crossover around 64–128 segments. *Auto-compaction at threshold ≥16 keeps us in the always-faster regime.*

**Iteration over all keys (GC mark phase):** 2.2 ms for 50 000 entries — comparable to redb's `table.iter()`.

**Compaction throughput:**

| input segments × entries | total entries | compact time |
|---:|---:|---:|
|  4 × 1 250 |  5 000 |   2.2 ms |
| 16 × 1 250 | 20 000 |   7.0 ms |
|  8 × 6 250 | 50 000 |  24.9 ms |
| 64 × 1 250 | 80 000 |  45.3 ms |

~500–800 ns per entry. Sub-50ms even at 80k entries — invisible in practice.

### Architecturally different: deletion

`RedbBlobStore::delete_keys` does in-place removal in one write txn (sub-millisecond for any K). `SegmentStore` deletion is **compaction-with-filter** — O(total live entries), ~25–45 ms regardless of K.

Fine for our actual GC pattern (rare bulk sweep). Would be wrong for hypothetical fine-grained per-key deletion. If we ever need that, the fix is **tombstone segments** (deletion = tiny marker segment, merged at read time, physically removed at next compaction). Not implemented in the spike; not required for current usage.

### Not measured (acceptance criteria for the plan, not the spike)

1. **Linux + Windows numbers.** All measurements are macOS APFS. Direction of result should hold; ratios will shift. Plan must add cross-platform benches.
2. **Real `CachedFileFact` payload distribution.** Uniform 256 B is a simplification; production is tail-heavy. Affects file sizes, not algorithmic shape.
3. **fd / mmap pressure under runaway segment growth.** Real risk only if compaction is broken; the trigger threshold guards against it.
4. **Compaction reliability** under crash / kill mid-run. Atomic-rename guarantees the new segment publishes before old ones are unlinked, but lock recovery (stale `.compact.lock` after a SIGKILL) needs explicit handling.
5. **Watcher / long-lived process end-to-end.** napi `SollInner` running 100+ incremental rebuilds must successfully compact in the background. Spike doesn't exercise this.
6. **Network/distributed filesystems** (NFS/SMB). We inherit git's compatibility envelope but it's not validated.

## Deoptimised access patterns

Measured and predicted slow paths, sorted by realistic exposure.

### Real risks (would happen in production)

| pattern | severity | mechanism | mitigation |
|---|---|---|---|
| segments accumulate in long-lived processes | **high** | every flush adds a file; index-build & lookup cost scale with segment count | auto-compaction at threshold ≥16 |
| stuck `compact.lock` after crash | **high** | no future compaction runs; segments grow unboundedly | PID-aware advisory lock with liveness check |
| many short-lived processes accumulate segments | **medium** | each CLI invocation flushes one tiny segment | opportunistic synchronous compaction at process start |
| in-process rayon write contention | low (parity) | `Mutex<Vec<pending>>` serialises puts | architecturally identical to today's `RedbBlobStore`; sharded pending if profile demands |
| Windows unlink of mapped-by-reader segment | medium | `unlink` fails on mapped file | defer unlink to next compaction or use `MOVEFILE_DELAY_UNTIL_REBOOT` |

### Measured deopt curves

**Flush granularity** (5000 entries total, 256 B payloads):

| flushes | per flush | write time | reopen | warm read ×10k |
|---:|---:|---:|---:|---:|
| 1 | 5000 | 3.0 ms | 0.7 ms | 1.2 ms |
| 100 | 50 | 56.6 ms | 5.7 ms | 4.5 ms |
| 1000 | 5 | 411.3 ms | 61.9 ms | 10.3 ms |

Per-flush fixed overhead ~400 µs. Crosses redb around 100–200 unconsolidated flushes.

**In-process Mutex contention** (5000 puts per thread):

| threads | wall time | ns/put |
|---:|---:|---:|
| 1 | 0.9 ms | 177 |
| 8 | 11.7 ms | 292 |
| 16 | 22.8 ms | 285 |

1.6× slowdown across 16 threads. Same architecture as `RedbBlobStore::put` today, so parity not regression.

### Architectural deopts (no measurement — by design)

| pattern | severity | reason |
|---|---|---|
| fine-grained per-key deletes | high *if exposed* | each delete = full compaction (~25–45 ms regardless of K) |
| sorted iteration / range queries | n/a | hash index has no order; not used today |
| in-place atomic update of an existing key | n/a | segments immutable; updates = new entry + dedup at compaction |
| atomic multi-key transactions across flushes | n/a | not used today; each `flush()` is atomic for its own batch |

### Single point of failure

The three high-severity rows above all reduce to **compaction must run reliably**. The compaction spike (`spike-snapshot/compactor.rs`, `compact_*.rs`) validates each acceptance criterion empirically; results below.

#### Compaction spike: scenarios validated

| scenario | spike binary | result |
|---|---|---|
| 8 processes race for the lock | `compact-race` | 1 won in 4.5 ms; 7 bailed cleanly in <600 µs; final state has 1 segment, 0 missing keys, 0 stale lockfile |
| Lockfile abandoned after `SIGKILL` of holder | `compact-stale-lock` | parent reclaims the lock automatically, compaction completes, 0 missing keys |
| Reader running during compaction | `compact-with-reader` | reader holds `Arc<Segment>` mmaps; after compactor unlinks the old segments, reader serves 14.6M reads with 0 misses, 0 garbled bytes (POSIX mmap survives unlink) |
| `SIGKILL` mid-compaction | `compact-kill` | post-kill state had 32 .seg + 1 .tmp + lockfile; next compactor swept .tmp, reclaimed lock, merged to 1 .seg, 0 missing keys |
| Auto-trigger at threshold=16 across 200 flushes | `compact-auto` | segment count oscillates 1–16 instead of growing to 200; flush latency bounded |

#### Auto-compaction effect (200 flushes × 50 entries)

| flush # | segs (no auto) | segs (auto t=16) |
|---:|---:|---:|
|  20 |  20 |  4 |
|  60 |  60 | 12 |
| 100 | 100 |  4 (just compacted) |
| 200 | **200** | **8** |

Without auto-compaction segment count grows unboundedly; with it, count is bounded above by 16 (compaction triggers when the next flush would push it past the threshold).

#### Locking model proven by the spike

```rust
// compactor.rs (excerpt)
// 1. open <packs>/.compact.lock R/W, create if missing
// 2. flock(LOCK_EX | LOCK_NB)
//    → success: write our PID, return Acquired guard
//    → EWOULDBLOCK: read existing PID,
//                    kill(pid, 0) liveness probe,
//                    if dead, unlink + retry once,
//                    if alive, return HeldByLive
// 3. Drop guard → unlink lockfile, close fd → flock released
```

The race spike demonstrates this is correct under 8-way contention with sub-millisecond bail latency.

#### Crash safety mechanism

```
stable state: packs/[old_segments...]
compactor running:
  packs/[old_segments...] + packs/<new>.tmp     ← SIGKILL here = OK
  rename(<new>.tmp, <new>.seg)                  ← atomic
  packs/[old_segments...] + packs/<new>.seg     ← SIGKILL here = OK (just dup data)
  unlink each old segment
  packs/[<new>.seg]                             ← done
```

At every step, the data is consistent: either readers see the old segments (no new yet), or both sets (`get` returns either, both correct, content-addressed), or just the new merged segment. The `.tmp` file is never visible to a reader (only `.seg` extensions are loaded). Next compactor's `sweep_stale_temps` cleans up.

If any of the spike scenarios above had failed, the segment store would regress worse than redb on the deopt curves earlier in this document. Since they all pass, the segment store dominates redb across the realistic operating envelope.

## Honest scope of the win

The headline finding holds for **the workloads we actually run today**: CLI invocations and napi sessions with manageable rebuild counts. The win is contingent on:

- **Auto-compaction runs reliably** (plan must specify trigger, recovery, lock cleanup).
- **Deletion stays batch-mode** (current GC pattern; tombstones if that ever changes).
- **Cross-platform validation** lands before declaring full victory.

With those caveats, segment store is faster than redb on every measured operation across the realistic operating envelope, while solving the multi-process locking problem.

## Decision matrix

| approach | solves 1a (parallel reads) | solves 1b (parallel writes) | write perf vs redb | read perf vs redb | implementation cost | dep cost |
|---|---|---|---|---|---|---|
| Status quo (redb) | ❌ | ❌ | baseline | baseline | 0 | 0 |
| Retry on `DatabaseAlreadyOpen` (option C) | partial (sequential) | ❌ | same | same | tiny | 0 |
| Loose-only (Hypothesis 1) | ✅ | ✅ | **165× slower** | 343× slower | small (~150 LOC) | 0 |
| LMDB via heed | ✅ | ❌ (single-writer) | ~equal | ~equal | medium | C dep |
| **Segment store (Hypothesis 2)** | **✅** | **✅** | **5× faster** | **4× faster** | small (~200 LOC + compactor) | 0 |
| Reuse `gix-pack`/`gix-odb` | ✅ (via segments) | ✅ | similar to segment | similar to segment | medium (shape mismatch) | **+201 deps** |

## Recommended next step

Brief + plan a `crates/store` change that:

1. Introduces `SegmentStore` as a new `BlobCache` impl alongside `RedbBlobStore`.
2. Switches `GitCache` to `SegmentStore` by default; keeps redb behind a feature flag for one release for fallback.
3. Adds `reprepare-on-miss` to the read path.
4. Adds an explicit `compact()` operation under advisory `flock`, triggered by `flush()` when segment count > N.
5. Vendors all the format + lock code; adds no new deps beyond `memmap2` (already a `git-odb` dep).
6. Includes a Linux + macOS bench in `crates/store/benches/` so we re-validate the perf numbers in CI.

The spike artefacts (`/tmp/soll-blob-spike/{src/segment.rs, src/bin/seg_concurrency.rs, src/bin/microbench3.rs}`) are referenced as the design source.
