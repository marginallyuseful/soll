# Blob store deep-dive

The blob store is `soll-store`'s content-addressed persistence layer for
`CachedFileFact` values. It replaces the previous embedded-KV implementation
(redb) whose database-level write lock caused parallel `soll` invocations on
the same workspace to silently deopt to no-cache.

This document is the **single source of truth** for:

- The on-disk segment file format.
- The locking model and PID-aware stale-lock recovery.
- The auto-compaction policy and lifecycle.
- The reprepare-on-miss + mtime-debounce read model.
- The tombstone-deferred GC contract.
- What is explicitly out of scope (Windows, network FS, redb migration, etc.).

> **Pointer to the design history.** The brief, brainstorm transcript, and
> implementation plan live under `docs/briefs/29-segment-blob-store.md` and
> `docs/plans/done/29-segment-blob-store.json`. Performance numbers from the
> standalone spike are in `docs/spikes/blob-store/findings.md`.

## High-level shape

```
.git/soll/
  packs/
    <seq>-<session>.seg     ── one segment per flush, immutable after publish
    <seq>-compact.seg       ── compaction output (replaces N input segments)
    .compact.lock           ── PID-aware advisory flock, held only during compaction
    .tombstones             ── append-only file of hex keys scheduled for deletion
  manifests/                ── per-commit Manifest files (separate concern)
```

A `SegmentStore` is a directory of immutable segments plus the live coordinator
that owns the in-memory segment list, the pending-write buffer, and the
compactor handle.

Code map:

| Concern                  | Module                                         |
|--------------------------|------------------------------------------------|
| File format constants    | `crates/store/src/segment/format.rs`           |
| Mmap reader              | `crates/store/src/segment/reader.rs`           |
| Writer (temp + rename)   | `crates/store/src/segment/writer.rs`           |
| Coordinator + APIs       | `crates/store/src/segment/store.rs`            |
| Advisory flock + PID probe | `crates/store/src/segment/lock.rs`           |
| Compaction body          | `crates/store/src/segment/compactor.rs`        |
| BlobCache trait adapter  | `crates/store/src/segment/blob_cache_impl.rs`  |

## Segment file format (v1)

All integers are little-endian. The trailer is at the end of the file so
readers can locate the index without parsing the payload region:

```
┌──────────────────────────────┐ offset 0
│ MAGIC          "SLLB" (4)    │
│ FORMAT_VERSION u32 = 1       │
│ COMPRESSION    u8 = 0 (raw)  │
│ RESERVED       [u8; 3] = 0   │
├──────────────────────────────┤ offset HEADER_SIZE (12)
│ payload region — concatenated│
│ raw postcard payloads        │
│ (no per-payload framing)     │
├──────────────────────────────┤ offset = index_off (in footer)
│ index entries — fixed size:  │
│   key:        [u8; 8]        │
│   offset:     u64            │
│   len:        u32            │
│ × entry_count                │
├──────────────────────────────┤ EOF − FOOTER_SIZE (24)
│ index_off     u64            │
│ index_len     u64            │
│ entry_count   u32            │
│ TRAILER_MAGIC "SLLE" (4)     │
└──────────────────────────────┘ EOF
```

Filename: `<32-hex-seq>-<16-hex-session>.seg` (writer-flushed) or
`<32-hex-seq>-compact.seg` (compactor output). The leading sequence is a
monotonic counter so lexicographic sort matches publish order — this is what
`SegmentStore::open` uses to seed the segment list newest-last and what the
compactor uses to merge oldest-first (last-write-wins).

The compression byte exists for future expansion. v1 readers reject any
non-`COMPRESSION_RAW` value via the same skip-unparseable path described below.

### Unified skip-unparseable rule

`Segment::open` returns `Ok(None)` (a logged warn, treated as a cache miss)
for **every** of the following:

- The file is shorter than `HEADER_SIZE` or `FOOTER_SIZE`.
- The magic bytes do not match.
- The `FORMAT_VERSION` is not 1.
- The `compression` byte is not `COMPRESSION_RAW`.
- The trailer magic does not match.
- The index region is truncated or offset out of bounds.
- The `mmap(2)` call itself fails (fd exhaustion, ENOMEM, …) — SEG-015.

This uniform rule means a single error branch covers crash-truncated writes,
unknown format versions, resource-exhaustion failures, and partially-written
compaction outputs. `SegmentStore::open` simply accumulates `Ok(Some)` entries
and ignores `Ok(None)` so a broken segment cannot wedge the open path.

## Concurrency model

### Writers

Each writer process opens its own `SegmentStore`. `put()` buffers `(key, bytes)`
in an in-memory pending queue. `flush()`:

1. Drains the pending queue.
2. Writes the new segment to `<seq>-<session>.seg.tmp` via `BufWriter`.
3. `fs::rename` to its final name (atomic on POSIX).
4. Inserts the freshly mmap'd segment into the live segment list under a
   write lock.
5. Sets `self_flushed = true` so a subsequent `reprepare()` on this same
   process short-circuits without trusting filesystem mtime granularity
   (brainstorm-E in the brief).
6. Spawns the background compactor if `segment_count > COMPACT_THRESHOLD`
   (SEG-010).

No `fsync` is issued (brainstorm-I): we match git's `core.fsyncObjectFiles`
default. On a host crash the partially-written `.tmp` will be swept by the
next compactor (`sweep_stale_temps`), and segments that already made it past
the rename are durable because the rename itself is atomic.

### Readers

Readers also open their own `SegmentStore`. `get(key)`:

1. Walks `pending` newest-first under a lock.
2. Walks the in-memory segment list newest-first under a read lock.
3. For each segment, looks up `key` in the parsed in-memory index. On a hit,
   returns a copy of the payload slice from the mmap region.

**Mmap survives unlink.** When the compactor unlinks an absorbed segment, any
process (or thread within this process) still holding the `Arc<Segment>` keeps
the underlying inode alive via the open mmap fd. New `open()` calls will not
see the unlinked file, but in-flight reads continue to serve correctly — this
is the POSIX guarantee SEG-018 exercises.

### Reprepare-on-miss (SEG-006 / SEG-013)

A reader process whose segment list is stale (because another process has
flushed segments since this process opened the store) would otherwise miss
keys that are physically present on disk. `reprepare()` rescans `packs/` and
loads any segments not already in the list. It is called:

- Automatically inside `get_with_retry`: get → on miss, reprepare → get again.
- Explicitly at well-defined "we might be stale" entry points:
  - `SollInner::build` and `SollInner::rebuild` in `crates/napi/src/graph_api.rs`.
  - `gc::reachability_gc` in `crates/store/src/gc.rs`.

`reprepare()` short-circuits in exactly one case: `self_flushed == true`.
After a same-process `flush()`, the in-memory segment list contains every
segment this process has produced and there is nothing for `reprepare` to
discover from the same process. Long-running processes that need to observe
peer flushes call `reprepare` again at the well-defined entry points listed
above (those are the points where a peer might have written something).

In every other case `reprepare()` reads `packs/` and diffs the on-disk
`*.seg` set against the in-memory set; any new file is mmap'd and added. We
deliberately do *not* short-circuit on `mtime` equality — second-granular
filesystems (ext4 on some Linux CI runners) can report an unchanged `mtime`
even when a peer's rename within the same wall-clock second has added a
new segment, and a debounced `reprepare` would miss it silently — the
exact failure mode SEG-013 was meant to eliminate. The fallback read is
bounded by `COMPACT_THRESHOLD` (=16) in steady state, so the cost is a
handful of syscalls per call.


### Compaction (SEG-009, SEG-010)

Compaction is triggered automatically by `flush()` when `segment_count >
COMPACT_THRESHOLD` (= 16). The trigger is **background-only**: a thread is
spawned (or coalesced with) to run `compact_with_lock` so the calling flush
does not block. `SegmentStore::Drop` joins the handle so the process never
exits mid-compaction (which would leave a stale `.compact.lock` and an
orphaned `.tmp` for the next process to clean up).

The compaction body (`compact_with_lock`):

1. `try_acquire` the advisory `flock` on `packs/.compact.lock`.
   - On success: the lockfile is overwritten with our PID for liveness probing.
   - On `EWOULDBLOCK`: read the holder's PID, probe with `kill(pid, 0)`. If
     the holder is alive, return `Ok(None)` (HeldByLive — the existing
     compactor will absorb our work). If `ESRCH`, unlink the stale lockfile
     and retry once.
2. `sweep_stale_temps`: unlink any `*.tmp` files left behind by interrupted
   writers or compactors. Safe because every live writer renames its `.tmp`
   before any reader observes it.
3. `take_tombstones`: atomically read-and-clear `packs/.tombstones` so we
   know which keys to drop from the merged output.
4. List `*.seg` files oldest-first. If fewer than 2 exist, return `Ok(None)`
   (nothing to merge).
5. Build the merged `FxHashMap<Key, Vec<u8>>` by walking each input segment
   oldest-first; later segments overwrite earlier (last-write-wins). Keys
   present in tombstones are skipped.
6. `write_segment` to `<seq>-compact.seg`.
7. Unlink each absorbed segment. Errors here are best-effort; the next
   compactor will re-merge any leftovers.
8. Drop the `LockGuard` — the destructor unlinks `.compact.lock`.

### PID-aware stale-lock recovery (SEG-008)

A `kill -9` on a compaction holder (or a host crash mid-compaction) leaves
the lockfile on disk with the dead PID inside it. The next compactor's PID
liveness probe converts that into ESRCH, the stale file is unlinked, and
the retry succeeds. This is the recovery path SEG-016 and SEG-017 stress.

A self-PID guard (the implementation checks whether the PID in the lockfile
is the current process before deciding it is "stale") avoids the pathological
case of a process unlinking its own active lockfile.

## Tombstone-deferred GC (SEG-007)

`SegmentStore::delete_keys(&keys)` does **not** physically remove keys. It
appends 16-character hex lines to `packs/.tombstones` (opened with `O_APPEND`
for crash-safety). The next compaction calls `take_tombstones`, atomically
moves the file to `.tombstones.processing`, parses it, and honors the drop
set when building the merged segment. On success the processing file is
unlinked.

Why deferred: a concurrent flusher and a concurrent GC would otherwise race
on the segment list. Tombstone-defer turns "GC removes a key" into "GC schedules
a removal" so the two operations cannot conflict. The actual byte removal
happens at the next compaction, which already serializes on the advisory lock.

`gc::reachability_gc` and `gc::collect_cache_info` rely on this contract.

## Auto-compaction policy

| Knob                | Value | Rationale                              |
|---------------------|-------|----------------------------------------|
| `COMPACT_THRESHOLD` | 16    | Spike validation: warm `get` latency stays in the always-faster regime against the previous redb-backed store for segment counts 1–16. |
| Trigger             | After successful `flush()` | Both napi (long-lived) and CLI (always flushes once on exit) hit this path. |
| Coalescing          | At most one inflight compactor per process via `Mutex<Option<JoinHandle<()>>>` | Repeat callers observe a live handle and return immediately. |
| Cap per pass        | 8 inner iterations | Bounds a pathological hot-loop where a writer flushes faster than the compactor folds. |
| Drop lifecycle      | `SegmentStore::drop` joins the handle | Processes never exit mid-compaction. |

## Out of scope

The following are deliberate non-goals in v1 and are tracked in the brief
under brainstorm-G / brainstorm-H:

- **Windows.** `SegmentStore::open` returns `io::ErrorKind::Unsupported` on
  non-Unix. `GitCache::open` propagates that as `None` and the pipeline runs
  without a blob cache, matching the legacy behavior under any cache failure.
- **Network filesystems** (NFS, SMB). Advisory `flock` semantics on these
  filesystems are unreliable; users who run Soll over NFS get the no-cache
  fallback via the same mechanism.
- **Tombstone segments.** Tombstones live in a separate file, not embedded
  in segments. This keeps the segment format simple and avoids the "logical
  delete" complexity of LSM-tree designs.
- **Sorted iteration.** Segments are hash-indexed; we do not maintain a
  sorted key iteration order. GC iterates the segment indices directly.
- **Migration from the legacy `blobs.redb`.** The previous database file is
  left on disk untouched after the switch. Operators clean it up manually.
- **`fsync` on flush.** Matches git's `core.fsyncObjectFiles` default.
  Crash recovery is handled by `sweep_stale_temps` + the skip-unparseable
  rule rather than by per-write durability.

## Performance

The spike (`docs/spikes/blob-store/findings.md`) validated:

- Bulk write 5_000 keys: comparable to the previous store within 10%.
- Warm random `get` at N segments ∈ {1, 16, 64, 256}: always faster than the
  legacy store at N ≤ 16; ~equal at N = 64; ~2× slower at N = 256 (which is
  why we bound the steady state at 16 via auto-compaction).
- Compaction 50k keys: sub-second on commodity hardware.

Production benches live in `crates/store/benches/segment_store.rs` and run as
a Criterion harness. They cover the same five shapes the spike measured. CI
runs them in `--test` mode (single iteration each) to keep the verify budget
small; full runs are manual.

## Acceptance criteria coverage

| AC | Test                                                                                  |
|----|---------------------------------------------------------------------------------------|
| 1  | `crates/store/tests/segment_ac_lock_race_tests.rs` (8 processes race for the lock)   |
| 2  | `crates/store/tests/segment_ac_sigkill_tests.rs::ac2_*`                              |
| 3  | `crates/store/tests/segment_ac_reader_during_compaction_tests.rs`                    |
| 4  | `crates/store/tests/segment_ac_sigkill_tests.rs::ac4_*`                              |
| 5  | `crates/store/tests/segment_ac_auto_compaction_tests.rs`                             |
| 6  | `crates/store/tests/segment_ac_multi_process_tests.rs`                               |
| 7  | `crates/integration-tests/tests/segment_parallel_soll_tests.rs`                      |
| Napi soak | `crates/napi/tests/segment_napi_soak_tests.rs`                                  |
