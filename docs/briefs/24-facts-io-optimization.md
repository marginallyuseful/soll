# 24 — Facts I/O Optimization

## Problem

The parallel facts collection phase dominates total build time for large
repositories. On personio-web (70,799 files):

- `factsParallelMs` = 1,647ms (62% of total 2,641ms)
- `factsMergeMs` = 153ms (6%)

Three sources of overhead have been identified:

1. **Redundant `stat` syscalls** — every file calls `vfs.file_size()` before
   reading, just to skip files > 100 KiB. That is 70K `stat(2)` syscalls
   whose answers are already available in the git index.

2. **Sequential merge phase** — each rayon task creates a local `Interner`,
   then a single-threaded merge pass remaps every `InternId` from local
   interners into the shared interner. For 70K files this costs ~153ms and
   involves ~170 lines of `remap_*` machinery.

3. **Poor I/O locality** — rayon's work-stealing scatters file reads across
   unrelated directories, defeating the kernel's dentry and page caches.

## Design

### Part A: Eliminate stat via git index size

The git index already contains `IndexEntry.stat.size` for every tracked
file. We build a `FxHashMap<String, u32>` from the parsed git index and pass
it into `CollectFactsContext`. Per-file, the parallel task checks this map
before calling `vfs.file_size()`:

- **Hit (tracked file)**: compare `index_size > MAX_PARSE_SIZE` — skip the
  file without any syscall.
- **Miss (untracked/dirty)**: fall back to `vfs.file_size()`.

This is safe because the size check is a soft optimization, not a
correctness boundary. If the index records a stale size and the file has
since grown past 100 KiB, we read it, the parser processes it, and the
graph is correct (just slightly more work for one file).

**Data flow:**

1. `graph_builder.rs` extracts `snapshot.git_index`.
2. Build `index_sizes: FxHashMap<String, u32>` from
   `git_index.entries()` — one pass, keyed by `entry.path` (root-relative).
3. Store in `CollectFactsContext` as
   `pub index_sizes: Option<&'a FxHashMap<String, u32>>`.
4. In `collect_facts`'s per-file closure: check `index_sizes` first, fall
   back to `vfs.file_size()` on miss.

**Estimated savings**: 80–150ms (eliminates ~70K stat syscalls).

### Part B: Concurrent interner — eliminate merge phase

Replace the per-task local `Interner` + sequential remap pattern with a
`ConcurrentInterner` backed by `DashMap` that all rayon tasks share.

**Type:**

```rust
pub struct ConcurrentInterner {
    /// Forward map: string → InternId (concurrent, sharded).
    forward: DashMap<String, InternId>,
    /// Monotonic ID counter for new strings.
    next_id: AtomicU32,
}
```

**Key operations:**

- `intern(&self, s: &str) -> InternId` — fast path: DashMap shard read
  lock, check exists, return existing ID. Slow path: use DashMap's
  `entry(s.to_owned()).or_insert_with(|| InternId(next_id.fetch_add(1, Relaxed)))`.
  The entry API holds the shard write lock, so only one thread allocates
  an ID for a given string — no wasted IDs from races.
- `into_interner(self) -> Interner` — drain DashMap after the parallel
  phase, build the sequential `Interner` (with reverse `Vec<String>` for
  `resolve()`) used by downstream phases.

**No reverse map during parallel phase.** The parse path is write-only:
`intern()` is called ~20-30× per file; `resolve()` is not called during
normal parsing. If a fact collector needs `resolve()`, a linear scan
fallback suffices (called <10 times total).

**Contention profile:**

- DashMap default sharding: `num_cpus * 4` (~40 shards on 10 cores).
- With ~10 rayon threads and 40 shards, collision probability is ~25%.
- Write contention drops fast: after ~1000 files most specifiers are
  already interned; subsequent calls hit the read path.
- Estimated cost: 2M calls × ~25ns avg ≈ 50ms (cheaper than 153ms merge).

**What gets deleted:** The entire `remap_*` machinery (~170 lines):
`remap_fact`, `remap_parsed_file`, `remap_import_record`,
`remap_export_record`, `remap_dynamic_import`, `remap_imported_name`,
`remap_exported_name`, `remap_module_specifier`, `remap_file_id`,
`remap_symbol_id`, `remap_intern_id`. `ExtractPayload::Parsed` simplifies
from `{ fact, local_interner }` to just `(FileFact)`.

**Cache hit path:** `from_cached` currently runs in the merge phase against
the shared interner. With the concurrent interner it runs inside the rayon
task — moving cache-hit interning from sequential to parallel.

**Estimated savings**: 100–153ms (eliminates merge phase, minus contention).

### Part C: Directory-sorted rayon dispatch

Group files by parent directory before dispatching to rayon so each thread
processes a batch of files from the same directory, maximizing kernel dentry
cache and page cache locality.

**Implementation:**

1. The file list from the git index is already lexicographically sorted —
   files in the same directory are adjacent.
2. Replace `files.par_iter().map(...)` with
   `files.par_chunks(CHUNK_SIZE).flat_map_iter(|chunk| chunk.iter().map(...))`.
3. Chunk size: 64 files. For 70K files / 64 = ~1094 chunks across ~10
   threads — enough granularity for rayon's work-stealing to balance load.

**Why this helps:** When a thread processes `src/components/A.tsx`,
`src/components/B.tsx`, `src/components/C.tsx` in sequence, the kernel's
dentry cache for `src/components/` is hot — `open()` for B and C skips
path resolution. With scattered access, every `open()` traverses the full
path from root.

**Risk:** Directories with many small files finish faster than directories
with fewer, larger files. Rayon's work-stealing mitigates this at the chunk
level — a thread that finishes its chunk early steals from another.

**Estimated savings**: 30–80ms (depends on dentry cache pressure).

## Combined expected impact

| Phase | Before | After | Savings |
|-------|--------|-------|---------|
| stat syscalls | ~100ms | ~0ms (git index) | ~100ms |
| Parallel parse | ~1,647ms | ~1,550ms (locality) | ~80ms |
| Merge phase | ~153ms | ~0ms (concurrent interner) | ~153ms |
| Interner contention | 0ms | ~50ms (new cost) | −50ms |
| **Total** | **~1,900ms** | **~1,600ms** | **~280ms** |

Conservative estimate: **250–300ms** improvement on personio-web (70K files).

## Dependencies

- `dashmap` crate added as dependency to `filescope-core`.

## Scope exclusions

- No changes to the resolve loop (separate design).
- No mmap-based I/O (marginal benefit for small files).
- No changes to the cache tier-1/tier-2 logic (orthogonal).
