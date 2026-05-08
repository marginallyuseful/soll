# 29: Segment-Based Blob Store (replace `RedbBlobStore`)

> **STATUS: APPROVED** — brainstorm completed 2026-05-08. Locked decisions in
> the **Brainstorm outcomes** section below supersede the original draft's
> open-question section. Hand to `writing-plans`.
>
> Spike artefacts:
> - `docs/spikes/blob-store/findings.md` (full evidence + benchmarks)
> - `docs/spikes/blob-store/spike-snapshot/` (~600 LOC of working prototype)

## Brainstorm outcomes (2026-05-08)

The brainstorm walked ten plan-phase questions synthesised from the findings'
*Open questions*, *Boundary and shape proposal*, *Risks*, and *What the spike
does NOT cover* sections. The labels A–J below are the **brainstorm labels**
(not the original draft's A–J — see *Mapping to original draft questions* at
the end of this section).

### Locked decisions

| | Question | Decision |
|---|---|---|
| **A** | Flush granularity | One segment per rebuild in long-lived hosts (napi flushes after each rebuild; CLI flushes once at end). |
| **B** | Index format | **Inline** (`magic \| version \| payloads \| index \| footer`); single-rename atomic publish. |
| **C** | Compression | **Raw `postcard`** for v1; reserve `compression: u8` byte in segment header so future zstd is a format-version bump, not a migration. |
| **D** | Compaction trigger | **N=16, background post-flush thread.** Plan must spec join-vs-detach on `Drop`; reconsider opportunistic-at-open as a backstop. |
| **E** | Reprepare-on-miss debounce | mtime-of-`packs/` debounce, cached under same `RwLock` as segment list. In-process `flush()` bumps cached mtime explicitly so the in-process fast path doesn't depend on FS mtime granularity. |
| **F** | Cross-process invalidation for long-lived readers | Explicit `SegmentStore::reprepare()` at well-defined entry points (rebuild start in napi, GC start, any future bulk-index API). No watchman/external trigger in v1. |
| **G** | Windows mapped-file unlink | **Ignore Windows in v1.** `SegmentStore::open()` on Windows returns "no cache" (graceful, mirrors today's silent-deopt). Document as explicitly out of scope. |
| **H** | Migration & rollback | **Hard cut.** Delete `RedbBlobStore` impl + `redb` dep. Leave existing `blobs.redb` to age out (no read-through migration, no delete-on-open, no feature-flag fallback). |
| **I** | Fsync posture | **None.** No `sync_data` / `sync_all`. Reader skips unparseable segments (uniform rule covering crash-truncation, unknown version, unknown compression). No read-side hash verify. |
| **J** | Bench & test coverage | Linux + macOS bench matrix in CI under `crates/store/benches/`. Real-OSS-repo benches go in the **post-plan** integration suite (not synthetic fixtures). Port `compact-kill` to `crates/store/tests/`. Add napi soak test (100+ rebuilds in one process) to `crates/integration-tests/`. |

### Plan-phase TODOs surfaced during brainstorm

These are decisions the plan must address but that aren't 1:1 with the A–J
decisions above:

1. **D follow-ups** — Background compactor: join-vs-detach on `Drop`; whether
   opportunistic-at-open is a free backstop on top of background; verify
   Windows behavior is moot under G.
2. **F adjacent** — GC's `keys_not_in` → `delete_keys` race under concurrent
   flushers. Likely either an advisory `<root>/.gc.lock` that flushers
   test-and-skip, or tombstone-defer-to-compaction. Out of scope for F's
   reprepare model; decide in plan.
3. **B/I unified rule** — Reader's "skip unparseable segments, log warning,
   treat as cache miss" is the unifying mechanism for unknown format
   version, unknown compression code, crash-truncated segment, torn index
   footer. Codify as a single behavior in `Segment::open`.
4. **H follow-up** — Decide whether to keep the `BlobCache` trait or fold its
   API directly onto `SegmentStore`, given there is now exactly one impl.
5. **J3-(4)** — `compact-kill` test ported to `crates/store/tests/` must use
   the same advisory-lock-recovery + `.tmp` sweep mechanisms validated by
   the spike (PID liveness probe via `kill(pid, 0)`).

### Mapping to original draft questions

The original draft's open-question A–J labels are different from the
brainstorm's. Resolution status against the original draft:

| Original | Topic | Resolution |
|---|---|---|
| draft-A | Sync vs background trigger; also at open?; threshold | **Brainstorm-D**: background, N=16, opportunistic-at-open flagged as plan-phase TODO. |
| draft-B | Wait vs bail on lock contention | Bail (per spike's `compact_with_lock`); plan codifies. |
| draft-C | Background-thread compaction lifecycle in long-lived processes | **Brainstorm-D** + plan-phase TODO #1 (join-vs-detach). |
| draft-D | Multi-process stampede at open() | Non-issue: stampede bail is sub-ms (proven by `compact-race`). Document, no code. |
| draft-E | fd / mmap pressure | Non-issue under N=16 cap. Plan must include fail-soft on `mmap` failure (fall through to no-cache rather than panic). |
| draft-F | Cross-platform validation | **Brainstorm-J**: Linux + macOS bench matrix; Windows out of scope per **Brainstorm-G**. |
| draft-G | Network filesystems (NFS/SMB) | Inherit git's compatibility envelope. Document as known-bad without explicit support. |
| draft-H | Lazy index | Reject. Auto-compaction caps segment count; eager index is fine. Document the rejection. |
| draft-I | Format versioning | **Brainstorm-B/I unified rule**: skip-unparseable handles all version mismatches uniformly. Compactor may opportunistically drop incompatible-version segments; never delete at `open()` (concurrent future-version `soll` may be running). |
| draft-J | Migration of `blobs.redb` | **Brainstorm-H**: hard cut. No importer. |

---

## Original draft (historical — superseded by Brainstorm outcomes above)

## Problem

`RedbBlobStore` (`crates/store/src/blob_store.rs`) holds a process-exclusive
`flock(LOCK_EX | LOCK_NB)` on `.git/soll/blobs.redb` from the moment
`Database::create`/`open` is called — for both reads and writes. redb has no
shared/read-only mode that avoids it. Source: `redb-2.6.3/src/tree_store/page_store/file_backend/unix.rs:37`.

Consequence: **any second `soll` process** (a CI matrix invocation, a watcher
running alongside a CLI command, parallel `soll_inspect` tool calls in pi)
hits `DatabaseAlreadyOpen` at open. Today the code (`RedbBlobStore::open` →
`.ok()?`) silently turns this into `None`, which propagates up to
`GitCache::open` returning `None`, which makes `cli/graph_builder.rs:279` and
`napi/graph_api.rs:148` build the pipeline with **no blob cache, no manifest
read, no manifest write, no oid snapshot** — i.e. a full cold reparse of
every file in the workspace.

Empirical confirmation: `/tmp/redb-spike/` shows the second process fails
instantly with `DatabaseAlreadyOpen` while the first holds the file open.

The user's stated goals, in priority order:

1. **Ideal:**
   - 1a. Clients read in parallel; only writes lock.
   - 1b. Clients can write in parallel via commutative append.
2. **Acceptable fallback:** clients read sequentially instead of falling into the cold-rebuild deopt.

## Design (validated by spike)

### Replace redb with a segment / LSM-shaped store

```
.git/soll/
  manifests/                                # unchanged: per-commit files
  packs/
    <seq>-<session_id>.seg                  # immutable segment files
    .compact.lock                           # advisory flock + holder PID
  oid-snapshot.bin                          # unchanged
```

Each `soll` invocation:

1. Buffers `(content_hash, postcard_bytes)` pairs in memory (matches today's
   `pending: Mutex<Vec<...>>`).
2. On `flush()`, writes **one** new immutable segment file containing all of
   them: header, per-entry `[key, offset, len]` table, then payloads.
   Atomic via temp + rename. Filename is unique per session, so two processes
   flushing simultaneously cannot collide.
3. Reads union across all visible segments via mmap. An in-memory
   `FxHashMap<Key, (segment_id, offset, len)>` is built once per `open()`.

### Concurrency model (proven)

| guarantee | mechanism | spike scenario |
|---|---|---|
| Parallel readers across processes | no flock anywhere on read path | `seg-concurrency` |
| Parallel writers across processes | unique segment filename per session | `seg-concurrency` (4+4 writers) |
| Same-key idempotency | content-addressed; bytes are deterministic; both copies dedup at compaction | `seg-concurrency` overlap workers |
| Reader staleness handling | git-style "reprepare-on-miss" — rescan `packs/` and retry | `compact-with-reader` |
| Compaction safety with running readers | `Arc<Segment>` keeps mmap alive; POSIX semantics survive `unlink` | `compact-with-reader` (14.6M reads, 0 misses) |
| Single-compactor invariant | advisory `flock(LOCK_EX \| LOCK_NB)` on `.compact.lock` | `compact-race` (8 processes) |
| Stuck-lock recovery | PID-aware: probe holder via `kill(pid, 0)`, reclaim if dead | `compact-stale-lock` |
| Crash-safety mid-write | temp + rename + sweep on next start | `compact-kill` (SIGKILL with leftover `.tmp`) |
| Bounded segment growth | auto-trigger `maybe_compact()` from `flush()` and `open()` at threshold N | `compact-auto` (200 flushes, count oscillates 1–16) |

### Performance (validated, macOS APFS)

| operation | redb today | segment store | result |
|---|---:|---:|---|
| bulk write 5 000 entries | 14 ms | **2.7 ms** | 5× faster |
| random get warm (≤16 segments) | 211 ns | **53 ns** | 4× faster |
| iterate 50 000 keys (GC mark) | comparable | 2.2 ms | parity |
| compaction 50 000 entries | n/a | 25 ms | invisible |
| cold open + index build (1 segment) | ~5 ms | **341 µs** | 15× faster |
| **multi-process parallel run** | **0** (deopt) | full speed | the whole point |

### Trade-offs (where redb still wins, contingent on auto-compaction)

| pattern | redb | segment store |
|---|---|---|
| warm get with 256 uncompacted segments | 211 ns | 380 ns (1.8× slower) |
| cold open with 256 uncompacted segments | ~5 ms | 14.3 ms (3× slower) |
| fine-grained per-key delete | sub-ms | 25–45 ms (full compaction) |

All three reduce to **compaction must run reliably**. Crossover threshold is
~64–128 segments. Auto-compaction at threshold ≥16 keeps us in the
always-faster regime.

## Acceptance criteria (from spike validation)

The production implementation must port these spike scenarios as integration
tests in `crates/store/tests/`:

1. **N processes race for the compaction lock** — exactly one wins, others
   bail in <1 ms, final state has the merged segment and zero stale lockfile.
2. **`SIGKILL` of the lock holder** — next process reclaims the lock via PID
   liveness probe, completes compaction, no missing keys.
3. **Reader during compaction** — reader holding `Arc<Segment>` mmaps serves
   correctly while compactor unlinks old segments; zero misses, zero garbled
   bytes.
4. **`SIGKILL` mid-compaction** — possibly leaves `.tmp` + `.compact.lock`
   behind; next compactor sweeps the `.tmp`, reclaims the lock, completes,
   zero missing keys.
5. **Auto-trigger** — 200 flushes with threshold=16 produces a segment count
   bounded by 16, not 200.
6. **Multi-process correctness** — N concurrent writers (mix of distinct +
   overlapping keys) and M concurrent readers all succeed; every key
   eventually visible; zero corruption.
7. **`DatabaseAlreadyOpen` regression test** — confirm via the existing
   `RedbBlobStore` flock semantics that today's code fails as documented;
   confirm via the new code that two processes succeed.

## Constraints

- **No new runtime dependencies beyond `memmap2`** (already a transitive dep
  via `git-odb`). The spike validated that `gix-tempfile`, `gix-lock`,
  `gix-pack`, etc. each pull in 64–201 transitive crates for capabilities we
  can vendor in <300 lines, with shape mismatches (8-byte keys vs 20/32-byte
  ObjectIds, `postcard` payload vs git object framing, no delta needs).
- **Same `BlobCache` trait surface** — `get` / `put` / `flush`. Drop-in
  replacement; no API change visible to `GitCache` or `cached_builder`.
- **No fsync on the data plane** by default — matches git's `core.fsync`
  default and today's redb behaviour. Cache loss on crash → cold rebuild.
- **Cache directory remains `.git/soll/`** — git-common-dir, shared across
  worktrees, gitignored. No migration drama: leave old `blobs.redb` for an
  external GC to clean up later, or implement a one-shot importer (open
  question).
- **Atomic-rename FS required** — same envelope as `.git/` itself.
- **Architectural deopts left in place:** segments are immutable; in-place
  updates and atomic multi-key transactions across flushes are not supported.
  We don't use them.

## Out of scope

- **Tombstone segments** for fine-grained deletes. Today's GC pattern is bulk
  sweep (compaction-with-filter handles it). If interactive per-key
  invalidation is added later, revisit.
- **Sorted iteration / range queries.** Hash index has no order; not used.
- **Migration of existing `blobs.redb`.** A one-shot importer is possible but
  the cache is regeneratable; the simpler path is to ship the new code and
  let GC eventually remove the orphan file.
- **CI artefact pack format.** `crates/store/src/pack.rs` exists for CI
  transfer. The segment format and the pack format may converge, but the
  unification can be a follow-up.
- **`gix-*` integration.** The spike showed shape mismatch for every gix
  crate that does what we need. Out of scope unless re-evaluated.
- **Windows `unlink` of mapped segment** — see Open Questions.

## Open questions for the brainstorm

These are deliberately under-specified; the next session should resolve them.

### A. Compaction trigger policy

The spike implements `maybe_compact(root, threshold)` and demonstrates that
threshold=16 keeps the segment count bounded. Open:

1. Should the trigger fire **synchronously** at `flush()`, or be dispatched
   to a **background thread**? Synchronous is simpler but adds 5–50 ms to
   the flushing process's wall time. Background is invisible but introduces
   thread-lifecycle questions (especially in napi: who joins the thread?).
2. Should the trigger **also** fire at `open()`? Yes for short-lived CLI
   processes that don't survive long enough for a `flush()`-triggered
   compaction, but it adds wall-clock cost to every cold open.
3. What threshold value? Spike used 16; not benchmarked against alternatives.

### B. Lock contention policy

`compact_with_lock` returns `Some` (won) or `None` (held by another live
process — bail). Bailing is correct for the auto-compactor (the other
process will compact for us). But: should we ever **wait** for the lock?
Probably not — if another compactor is running we trust it. Document the
choice.

### C. Background-thread compaction in long-lived processes

Watcher / napi `SollInner` calls `flush()` many times across a session. The
spike shows segment count oscillates 1–16 with synchronous compaction; that's
fine. But the sync compaction adds latency to whichever flush triggers it
(~25 ms for 50k entries). For napi consumers waiting on the result, that's
visible.

Resolution candidates:
- Spawn a detached `std::thread` from `flush()` when threshold exceeded.
  Lifecycle: thread holds an `Arc<Mutex>` to a state flag; compactor logs
  errors but never propagates them.
- Use a `OnceCell<JoinHandle>` so we never have more than one in-flight
  compactor per process.
- Keep it synchronous; document the latency budget.

### D. Multi-process auto-compaction stampede

If 8 short-lived `soll` processes start in quick succession and all see
"segment count > threshold" at `open()`, all 8 attempt to compact. 7 will
bail cleanly within <1 ms (proven), but they're still doing extra
`open()`+`fork()` work. Is this a real problem? Probably no — the bail is
fast. Document.

### E. fd / mmap pressure

Each segment = 1 fd + 1 mmap. macOS default ulimit is 256, Linux usually
1024. With auto-compaction at threshold=16 we never approach the limit; but
*if* compaction is broken (stuck lock) we could exhaust fds. Mitigation:
fail soft — if `mmap` fails during `open()`, fall through to no-cache rather
than panic.

### F. Cross-platform validation

All spike numbers are macOS APFS. Need Linux ext4 + (optional) Windows
NTFS benches before declaring victory:

- Direction of result (segment > redb) should hold.
- Ratios will shift: Linux open() is faster, so loose-vs-segment gap
  narrows; rename() is similar.
- **Windows: `unlink` of a mapped file fails.** Compactor must defer
  unlinks until readers release. Option: rename old segments to
  `*.unreachable` and sweep them at next compaction once nothing has them
  open. Needs cross-platform integration tests.

### G. Network filesystems

`.git/soll/` may live on NFS/SMB if `.git` does. Atomic rename has weaker
guarantees there. Same envelope as `.git/` itself, but worth documenting
as a known-bad configuration rather than letting it silently corrupt.

### H. Index-build cost vs lazy index

Spike builds the full hash index at `open()`. Cost: ~50 µs per segment.
For workspaces with massive segment counts, this is the cold-open dominant
term. Alternative: lazy per-segment index — only parse a segment's table
on the first `get` that needs it. Adds a lock per segment. Probably overkill
since auto-compaction caps segment count, but flag for the brainstorm.

### I. Format versioning and forward compatibility

Each segment carries `magic + version`. Today: incompatible-version
segments are silently ignored (treated as cache miss). Should we
explicitly delete them? Probably yes during compaction. Probably not at
`open()` (a future-version `soll` may be running concurrently).

### J. Migration

`blobs.redb` exists in deployed worktrees. Options:

1. **Ignore it.** New code creates `packs/`. `blobs.redb` is gitignored;
   it's never read again. Disk space held until manual cleanup.
2. **One-shot import on first run.** Read every key from `blobs.redb`,
   write into a new segment, delete the file. Adds startup cost on the
   first migration; relies on redb being readable (which it is — but
   we'd be importing while another process might still be using redb).
3. **Best-effort import on `open()` if the new store is empty.** Same as
   2 but skipped if we already have segments.

Lean towards (1). Postcard format is unchanged; we just won't have the
benefit of the old cache after the upgrade. The cost is one cold rebuild
per repo per upgrade — probably acceptable.

## Doc updates required

- `crates/store/README.md` — describe the new layout and the locking model.
- `docs/codebase-context.md` — index entry for the new design under the
  "store" section.
- `docs/context/blob-store.md` (new) — deep-dive: format, locking,
  compaction, recovery. Include the diagrams from `findings.md`.
- `docs/concept.md` / `docs/tech-strategy.md` — update any mentions of
  `RedbBlobStore` and the redb dependency.
- `Cargo.toml` (workspace) — drop `redb` dep from `crates/store/`.
  `memmap2` is already there via `git-odb`.

## What the next session should do (brainstorming hand-off)

1. **Read** `findings.md` and skim `spike-snapshot/` to internalise what was
   tested.
2. **Challenge** the open questions above. The trigger policy (A) and the
   long-lived-process compaction model (C) are the most consequential.
3. **Decide** on:
   - Synchronous vs background compaction (with which fallback?).
   - Migration story (recommend option J.1, but confirm).
   - Cross-platform scope: Linux must work; Windows blocking or follow-up?
4. **Refine** the acceptance-criteria list. The seven scenarios above are
   from the spike; the brainstorm may add more (e.g. "concurrent compactors
   producing the same segment-content hash" — interesting if we ever name
   compacted segments by content).
5. **Decide** whether to retain `RedbBlobStore` behind a feature flag for
   one release, or do a hard cutover. The spike argues for hard cutover
   (the new code is empirically more reliable on the failure modes that
   matter), but a flag is cheap insurance.
6. **Approve** the design with the user, then hand to writing-plans.

## References

- Spike findings & evidence: `docs/spikes/blob-store/findings.md`
- Spike source: `docs/spikes/blob-store/spike-snapshot/`
- Current implementation: `crates/store/src/blob_store.rs`,
  `crates/store/src/git_cache.rs`
- Consumer pipeline: `crates/graph/src/cached_builder.rs`,
  `crates/cli/src/graph_builder.rs`, `crates/napi/src/graph_api.rs`
- redb flock source (for the regression test):
  `redb-2.6.3/src/tree_store/page_store/file_backend/unix.rs:37`
- Git's prior art: `Documentation/technical/pack-format.txt` and the
  `reprepare_packed_git()` mechanism in `packfile.c`.
