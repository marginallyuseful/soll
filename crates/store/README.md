# soll-store

Serialization-stable cache layer for Soll's import graph analysis.

## Why this crate exists

Soll avoids re-parsing files that have not changed since the last run.
`soll-store` owns everything required to make that guarantee durable:

- The **on-disk types** (`CachedFileFact`, `Manifest`, `Pack`) that represent
  parsed facts in a format that survives process restarts.
- The **segment blob store** (`segment::store::SegmentStore`) that retrieves
  and persists facts by content hash via append-only mmap'd segment files.
- The **manifest layer** that indexes which facts belong to each git commit.
- The **orchestrator** (`GitCache`) that ties those layers together and places
  them inside `.git/soll/` so they are shared across worktrees.
- The **pack format** for seeding the cache from CI artifacts.
- The **GC routines** that keep the cache from growing without bound.

The crate intentionally has **no dependency on `soll-core`** so that the cache
schema can evolve independently of the in-memory graph representation.

For the segment store design — file format, locking model, compaction policy,
the unified skip-unparseable rule, and the platform deopt matrix — see
**[`docs/context/blob-store.md`](../../docs/context/blob-store.md)**.

## Where it sits in the architecture

```
discovery / git index
        │
        ▼
  facts::collect
   (parser crate)
        │  CachedFileFact
        ▼
  soll-store ◄──── .git/soll/
   GitCache              ├── packs/             (segment files *.seg,
        │                │                       compaction lock,
        │                │                       tombstones)
        │                ├── manifests/         (per-commit Manifest files)
        │                └── packs/             (CI transfer *.pack files —
        │                                        same dir, different ext)
        ▼
  graph builder
   (graph crate)
```

`soll-store` sits between the facts-extraction step and the import graph
builder. The parser produces `CachedFileFact` values; the store caches them by
content hash and indexes them per git commit so subsequent runs can skip files
that have not changed.

## Architecture

The cache is built from three complementary layers:

### Layer 1 — Segment blob store (`packs/*.seg`)

Each `CachedFileFact` is serialized with postcard and written to a `.seg`
segment file under `<root>/packs/`. Segments are **immutable** after publish:
writers buffer pending entries, then emit one segment file per `flush()` via
temp + rename. Readers `mmap` each segment once at `open()` time and serve
point lookups directly from the mapped index.

A background **compactor** folds the segment list back to ≤
`COMPACT_THRESHOLD` (16) once the threshold is crossed. Compaction takes a
PID-aware advisory `flock` on `packs/.compact.lock`, so cooperating
processes never produce torn writes or duplicate work.

This replaces the previous embedded-KV approach, which required exclusive
write access via a database file lock — the source of the parallel-soll
deopt that the segment store was designed to eliminate. See
`docs/context/blob-store.md` for the full design.

### Layer 2 — Per-commit manifests (`manifests/`)

A `Manifest` is a sorted list of `(path, content_hash)` pairs for every source
file at a specific git commit. Manifests are serialized with
[postcard](https://docs.rs/postcard) and compressed with zstd at level 3.

When Soll starts, `GitCache::resolve_manifest` walks first-parent ancestors
looking for a usable manifest. It returns a `ResolvedManifest` that tells the
pipeline exactly which files need verification (ancestor hit) and which can be
trusted without re-reading (exact hit at HEAD).

### Layer 3 — Git ODB integration

`GitCache` reads commits and trees directly from the git object database
without shelling out to `git`. This powers:

- Resolving `HEAD` to a commit OID.
- Walking first-parent ancestors for manifest lookup.
- Computing the set of files that changed between two commits for the
  `changed_since` field.
- Comparing git index OIDs against the HEAD tree for dirty-tree detection.

## Directory layout

```
.git/soll/
  packs/
    <seq>-<session>.seg            # immutable per-flush segment files
    <seq>-compact.seg              # output of a compaction pass
    .compact.lock                  # PID-aware advisory flock (held during compaction)
    .tombstones                    # GC-scheduled deletes (merged at next compaction)
    <40-hex>.pack                  # CI transfer packs (separate concept from .seg)
  manifests/                       # per-commit manifests: <40-hex>.manifest
  oid-snapshot.bin                 # per-worktree git index OID snapshot
```

The `.git/soll/` directory lives in the git **common directory**
(`git rev-parse --git-common-dir`), so the cache is shared automatically
across linked worktrees without any additional configuration.

## Key components

### `BlobCache` trait and `SegmentStore`

```rust
pub trait BlobCache: Send + Sync {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact>;
    fn put(&self, fact: &CachedFileFact);
    fn flush(&self) -> Result<(), String>;
}
```

`BlobCache` is the abstraction for content-addressed fact storage. Writes are
buffered in memory and committed as a single segment file by `flush()`.
`SegmentStore` is the production implementation; it implements `BlobCache`
with postcard serialization. `GitCache` also implements `BlobCache` and
delegates to its inner `SegmentStore`.

### `Manifest` type and filesystem operations

`Manifest` holds the schema version, a collector fingerprint, and a sorted
`Vec<(String, [u8; 8])>` of path → content_hash entries. The module-level
functions in `manifest.rs` handle atomic writes (temp-file rename), reads, and
deletion:

```rust
write_manifest(manifests_dir, &commit_oid, &manifest)?;
let m: Option<Manifest> = read_manifest(manifests_dir, &commit_oid);
let oids: Vec<[u8; 20]> = list_manifests(manifests_dir)?;
delete_manifest(manifests_dir, &commit_oid)?;
```

### `GitCache`

The top-level entry point for git-based caching workflows:

```rust
// Open (or create) the cache for the repo at `root`.
let cache = GitCache::open(root)?;

// Resolve the best available manifest for HEAD.
let resolved = cache.resolve_manifest(
    /* max_depth */ 50,
    CACHE_SCHEMA_VERSION,
    &collector_fingerprint,
    config_hash,
);

// After processing, persist new blobs and write the manifest for HEAD.
cache.flush()?;
cache.write_manifest(&entries, &collector_fingerprint, data)?;

// Check whether the working tree is clean (index matches HEAD tree).
if cache.is_tree_clean() { ... }
```

`GitCache` also implements `BlobCache` directly, so it can be used as a
`&dyn BlobCache` wherever the trait is expected.

### Pack format

Packs are self-contained binary bundles for CI cache transfer (a different
concept from segment files — packs are versioned cross-host artifacts, segments
are local mmap'd storage):

```text
[8 bytes]  magic   = b"FSCPACK\0"
[4 bytes]  version = 1  (little-endian u32)
[N bytes]  zstd-compressed postcard-serialized Pack
```

A `Pack` contains a `Manifest` and all the blobs it references. **Thin packs**
omit blobs already present in a base commit's manifest, reducing CI artifact
size for incremental runs.

```rust
// Export a thin pack relative to a base commit.
export_pack(&blob_store, manifests_dir, &head_oid, Some(&base_oid), &output_path)?;

// Import a pack file to warm the local cache.
import_pack(&blob_store, manifests_dir, &pack_path)?;
```

### GC

Three complementary strategies keep the cache size in check:

- **`prune_stale_manifests`** — removes manifest (and pack) files whose
  filesystem mtime is older than a given `Duration`. Conservative: it never
  touches the blob store.
- **`reachability_gc`** — reads every surviving manifest, builds the union of
  referenced content hashes, then **records tombstones** in
  `packs/.tombstones` for any blob not in that set. The next compaction
  honors the tombstones and physically removes the bytes. This
  deferred-delete pattern resolves the race between GC and concurrent
  flushers (see SEG-007 in the plan history).
- **`collect_cache_info`** — returns a `CacheInfo` snapshot (manifest count,
  blob count, pack count, unreferenced blob count) without deleting anything.

## Platform support

The segment store relies on POSIX semantics (mmap that survives unlink,
advisory `flock`, `kill(pid, 0)` for liveness probing). On non-Unix targets
`SegmentStore::open` returns `io::ErrorKind::Unsupported`, and `GitCache::open`
propagates that as `None` so the rest of the pipeline runs without a blob
cache (the same behavior the legacy implementation exhibited under any cache
failure).

## How to use it

```rust
use std::path::Path;
use soll_store::{
    git_cache::GitCache,
    types::{CachedFileFact, CACHE_SCHEMA_VERSION},
};

fn example(root: &Path, collector_fingerprint: &[u8; 8]) {
    let cache = GitCache::open(root).expect("not a git repo");

    // Resolve the best manifest for the current HEAD.
    let resolved = cache.resolve_manifest(
        50,
        CACHE_SCHEMA_VERSION,
        collector_fingerprint,
        /* config_hash */ 0,
    );

    // Look up a cached fact by content hash.
    if let Some(fact) = cache.get(&[0u8; 8]) {
        println!("cache hit: {}", fact.path);
    }

    // Queue a new fact for writing.
    cache.put(&some_fact);

    // Commit all pending blobs to disk.
    cache.flush().expect("flush failed");
}
```

## How to develop

```bash
# Run all store tests.
cargo nextest run -p soll-store

# Run with a specific filter.
cargo xtask verify --filter store

# Full pipeline (fmt + clippy + nextest).
cargo xtask verify

# Run benches (Criterion).
cargo bench -p soll-store --bench segment_store

# Quick bench smoke (single iteration per group).
cargo bench -p soll-store --bench segment_store -- --test
```
