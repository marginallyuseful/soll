# 25: Cache Consolidation

## Problem

FileScope currently maintains two parallel cache systems:

1. **Legacy cache** (`.filescope/` per-worktree) -- stores facts, resolution cache, graph cache, extension index, topology, interner, and OID snapshots as separate flat files. Each worktree has its own copy. No sharing across worktrees.

2. **Git-aware cache** (`.git/filescope/` shared across worktrees) -- stores content-addressed file facts in `blobs.redb` and per-commit manifests. Currently only handles facts (parse results). Does not handle resolution, graph, topology, or extension index caches.

The dual-system adds maintenance burden, duplicates invalidation logic, and means four of the six cache types still cannot be shared across worktrees. The goal is to consolidate everything into the git-aware cache, remove the legacy system entirely, and delete the `FactsCache` trait, `FlatFileCache`, and `MemoryFactsCache`.

## Current cache inventory

| Cache type | Legacy location | Invalidation key | Content-addressable? | Scope |
|---|---|---|---|---|
| **Facts** (parse results) | `.filescope/cache.bin` | content_hash per file | Yes (pure function of file content + collector set) | Per-file |
| **Resolution** | `.filescope/cache.resolutions` | file_set_hash XOR config_hash | No -- depends on file set, topology, config | Per-(directory, specifier) pair |
| **Graph** | `.filescope/cache.graph` | HEAD_rev + file_set_hash + config_hash | No -- depends on entire file set + all resolutions | Global |
| **Extension index** | `.filescope/cache.ext-index` | file_set_hash | No -- pure function of which files exist | Global |
| **Topology** | `.filescope/cache.topology` | file_set_hash + pkg.json content hashes | No -- depends on which package.json files exist and their content | Global |
| **Interner** | `.filescope/cache.bin` (embedded) | N/A (reconstructed from facts) | N/A | Global |
| **OID snapshot** | `.filescope/cache.oids` | N/A (written every flush) | N/A | Per-worktree |

## Staleness analysis

### Why facts are easy

Facts are content-addressed: `content_hash -> CachedFileFact`. The same file content always produces the same parse result (given the same collector set, checked via `collector_fingerprint`). Facts are safe to share across worktrees, branches, and commits with no additional invalidation beyond the content hash.

### Why the other caches are hard

The remaining caches are **context-dependent** -- their correctness depends on the *environment* in which the build runs, not just individual file contents. Specifically:

**Resolution cache** depends on:
- The set of files that exist (a new file may satisfy a previously-unresolved specifier)
- Workspace topology (adding a package.json changes which bare specifiers resolve to local packages)
- Config (changing tsconfig paths changes resolution)
- Reducer set (different resolvers active = different resolution results)

**Graph cache** depends on:
- All of the above (it is built from resolution results)
- The complete set of file facts (any fact change can change edges)

**Extension index** depends on:
- The set of files that exist (it maps extensionless specifiers to actual file paths)

**Topology** depends on:
- Which package.json files exist
- The content of those package.json files

### Cross-worktree staleness scenarios

**Scenario 1: File set divergence**
Worktree A (branch `feature-a`) has file `src/utils.ts`. Worktree B (branch `feature-b`) does not. If both share a resolution cache, worktree B could serve a stale resolution for `./utils` that points to a file that does not exist in its file set.

**Scenario 2: Topology divergence**
Worktree A adds `packages/new-pkg/package.json`. Worktree B has not merged this change. A shared topology cache from A would include a package that does not exist in B's tree, causing incorrect workspace resolution.

**Scenario 3: Partial overlap**
Both worktrees are on different commits but share 99% of files. A naive "invalidate everything if anything changed" approach would eliminate all sharing benefit. But a naive "share everything" approach risks staleness.

**Scenario 4: Dirty working tree**
A worktree has uncommitted changes that add/remove files or edit package.json. The committed topology (from a manifest) does not match the actual working tree.

## Design

### Principle: commit-keyed snapshots for context-dependent caches

The key insight is that context-dependent caches are a **pure function of the commit's tree contents** (modulo config, which changes rarely). We already have per-commit manifests that capture the file set. We extend this model: a commit's manifest becomes the anchor for ALL cache data associated with that commit.

For each commit where we write a manifest, we also write the resolution cache, graph cache, extension index, and topology -- all keyed to that commit.

### Extended manifest format

The manifest evolves from a simple file-list to a richer snapshot:

```rust
struct Manifest {
    schema_version: u32,
    collector_fingerprint: [u8; 8],
    /// Hash of the FilescopeConfig at write time.
    config_hash: u64,
    /// File entries: (path, content_hash).
    entries: Vec<(String, [u8; 8])>,
    /// Resolution cache entries from this build.
    resolutions: Option<Vec<ResolutionCacheEntry>>,
    /// Serialized graph cache from this build.
    graph: Option<Vec<u8>>,
    /// Extension index entries from this build.
    extension_index: Option<Vec<(String, String)>>,
    /// Serialized workspace topology from this build.
    topology: Option<Vec<u8>>,
}
```

All context-dependent caches travel together with the manifest because they share the same validity scope: they are correct for exactly the file set and topology captured in that manifest.

### Invalidation strategy per cache type

#### Facts (unchanged)

Content-addressed in `blobs.redb`. No change from the current git-aware cache. Safe to share unconditionally.

#### Resolution cache

**Stored in:** manifest (co-located with the file set it was built from).

**Validity rule:** A resolution cache is valid for a build IFF:
1. The manifest's `config_hash` matches the current config
2. The manifest's `collector_fingerprint` matches
3. The manifest's file set (entries) matches the current file set, OR the caller has computed the exact set of changed files and applies per-scope invalidation

**Cross-worktree safety:** Because resolutions are stored inside the manifest, and the manifest is keyed by commit, worktree B will only read resolutions from a manifest whose commit is an ancestor of B's HEAD. The `changed_since` diff tells us which directories changed, enabling the same per-scope invalidation logic that exists today:
- **Core/FileLocal** entries: invalidated when a changed file lives in the entry's directory
- **TopologyDependent** entries: invalidated when any package.json changed (detectable from `changed_since` + the file set)
- **Global** entries: invalidated when any file changed

**Exact hit (manifest commit == HEAD, clean tree):** All resolutions are valid. Zero invalidation overhead.

**Ancestor hit (manifest commit != HEAD):** Apply per-scope invalidation using `changed_since`. This is identical to the current `load_and_invalidate_resolution_cache` logic but uses `changed_since` from the manifest resolution instead of the OID-based `changed_file_set`.

**Dirty tree:** No resolution cache is loaded from a manifest (dirty tree = working tree differs from any committed state, so no commit-keyed data is trustworthy for context-dependent caches). The build runs cold for resolution. Facts still benefit from the blob store.

#### Graph cache

**Stored in:** manifest.

**Validity rule:** A graph cache is valid IFF:
1. The manifest is an exact hit (commit == HEAD)
2. The tree is clean (no uncommitted changes)
3. The config hash matches

The graph cache is an all-or-nothing cache -- any file change invalidates the entire graph. Therefore, it is only usable on exact manifest hits with a clean tree. Ancestor manifests do NOT provide a usable graph cache because the graph would need to be rebuilt for any changed file.

**Cross-worktree safety:** The graph is only loaded when the commit matches HEAD exactly and the tree is clean. This makes cross-worktree staleness impossible.

**Content-hash verification fallback:** Currently, `graph_builder.rs` has a slow path where it verifies each changed file's content hash against the facts cache. If all hashes match (meaning the files changed in git metadata but not content), the graph cache is still valid. This optimization is preserved: when OID changes exist but all changed files have matching content hashes in the blob store, the graph cache from the manifest can still be used.

#### Extension index

**Stored in:** manifest.

**Validity rule:** Valid IFF the file set has not changed (no files added, removed, or renamed).

**On exact manifest hit:** Valid unconditionally (the manifest's file set IS the current file set).

**On ancestor hit:** Valid IFF `changed_since` contains no added/removed files. In practice, any `changed_since` entry could be an add or remove, and we cannot distinguish edits from adds/removes using only `changed_since`. Therefore, the extension index is only used on exact hits. On ancestor hits, it is rebuilt (cheap: ~59ms).

**Cross-worktree safety:** Only used on exact hits, so no cross-worktree staleness.

#### Topology

**Stored in:** manifest.

**Validity rule:** Valid IFF no package.json files were added, removed, or edited since the manifest's commit.

**On exact manifest hit:** Valid unconditionally.

**On ancestor hit:** Valid IFF no path in `changed_since` ends with `package.json`. If any package.json changed, topology is rebuilt.

**Cross-worktree safety:** The check against `changed_since` prevents stale topology from being served.

#### Interner

**Stored in:** manifest (`interner_strings: Option<Vec<String>>`).

The persisted interner seeds `ConcurrentInterner::from_interner()` on warm starts, saving ~520ms of per-string allocation overhead on personio-web. The string table is the complete interner output from the build — all file paths, module specifiers, and symbol names ordered by `InternId`.

**Unique property: the interner is NEVER stale.** Unlike every other cache type, an old interner cannot produce incorrect results. It can only be:
- **Incomplete** — missing strings from new/changed files. Handled by the existing `lookup_or_intern` pattern: `Interner::lookup()` returns `None`, falls back to `Interner::intern()`.
- **Oversized** — containing strings from deleted files. Harmless — just extra memory (a few MB at worst).

**Validity rules (deliberately relaxed):**
- **Exact hit:** interner has all strings from that build. Use directly.
- **Ancestor hit:** interner has most strings. Use as seed — missing strings are interned on demand during parallel extraction. The `from_cached_with_interner` fast path still fires for all strings present in the interner.
- **Dirty tree:** safe to use. Edited files may introduce new specifiers/symbols, but existing strings remain valid.
- **Cross-worktree:** safe. Worktree B using worktree A's interner just has extra strings (from A's unique files) and misses some (from B's unique files).

**Excluded from packs:** CI packs set `interner_strings: None`. CI can reconstruct the interner from facts during the build. The interner is a warm-start optimization, not a correctness requirement.

#### OID snapshot

**Not stored in the shared cache.** OID snapshots are inherently per-worktree (they capture the git index state of a specific worktree). However, with the manifest-based approach, OID snapshots become less critical:

- **Current role:** The OID snapshot enables the `CacheValidator` which determines which files have changed since the last build (OID comparison + stat check). This drives both tier-1 cache eligibility and graph cache eligibility.
- **New role:** The `changed_since` field from `resolve_manifest` provides the same information (which files changed) via git tree diffs. For exact manifest hits, `changed_since` is `None` (no changes). For ancestor hits, it contains the precise list of changed paths.
- **Remaining need for OID snapshots:** The OID snapshot still serves one purpose that `changed_since` cannot: detecting **unstaged working tree modifications**. `changed_since` only captures committed changes between two commits. If the user has modified `src/foo.ts` without staging, the manifest cannot know this. The OID snapshot (comparing current git index OIDs against stored OIDs) can detect staged changes, and the stat check can detect unstaged changes.

**Decision:** Keep the OID snapshot mechanism but move it to the git-aware cache's per-worktree directory. The git directory structure already supports this: for linked worktrees, `.git/worktrees/<name>/` is worktree-specific. We store the OID snapshot there.

New location: `<git-dir>/filescope/oid-snapshot.bin` where `<git-dir>` is the worktree-specific git directory (`.git` for main worktree, `.git/worktrees/<name>` for linked worktrees).

### Data model changes

#### Manifest v2

```rust
/// Schema version bumped from 1 to 2.
pub const MANIFEST_SCHEMA_VERSION: u32 = 2;

struct Manifest {
    schema_version: u32,
    collector_fingerprint: [u8; 8],
    /// xxHash3-64 of the FilescopeConfig. Zero if no config.
    config_hash: u64,
    /// Sorted file entries: (root-relative path, content_hash).
    entries: Vec<(String, [u8; 8])>,
    /// Resolution cache. None on cold builds or when resolution was skipped.
    resolutions: Option<Vec<ResolutionCacheEntry>>,
    /// Postcard-serialized GraphCacheFile. None when tree was dirty or
    /// graph was not built (e.g., partial pipeline run).
    graph_bytes: Option<Vec<u8>>,
    /// Extension index entries: (specifier_key, resolved_path).
    extension_index: Option<Vec<(String, String)>>,
    /// Postcard-serialized WorkspaceTopology.
    topology_bytes: Option<Vec<u8>>,
    /// Persisted interner string table, ordered by InternId.
    /// Seeds ConcurrentInterner on warm starts. Never stale — safe to use
    /// from ancestor manifests. Excluded from packs (None).
    interner_strings: Option<Vec<String>>,
}
```

The manifest size increases, but zstd compression is very effective on this kind of structured data. Estimated manifest sizes:
- File entries: 70K files x ~80B = ~5.6MB uncompressed
- Resolution entries: ~200K entries x ~100B = ~20MB uncompressed
- Graph: ~5-10MB uncompressed
- Extension index: ~70K entries x ~60B = ~4.2MB uncompressed
- Topology: ~100KB uncompressed
- **Total uncompressed:** ~35-40MB
- **Zstd compressed:** ~3-5MB (zstd achieves 8-10x on this kind of data)

This is larger than the current ~1MB manifests but still very manageable. Manifest reads are not in the hot path (they happen once per build, before any parallelism).

#### OID snapshot location

Moved from `.filescope/cache.oids` to `<worktree-git-dir>/filescope/oid-snapshot.bin`.

#### blobs.redb (unchanged)

No changes to the blob store. It continues to store content-addressed `CachedFileFact` entries.

### New GitCache API

```rust
impl GitCache {
    // Existing methods (unchanged)
    pub fn open(root: &Path) -> Option<Self>;
    pub fn resolve_manifest(...) -> Option<ResolvedManifest>;
    pub fn write_manifest(...) -> Result<(), String>;
    pub fn is_tree_clean(&self) -> bool;
    pub fn blob_store(&self) -> &RedbBlobStore;

    // New methods
    pub fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]);
    pub fn load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>>;
}
```

The `ResolvedManifest` type gains the context-dependent cache data:

```rust
pub struct ResolvedManifest {
    pub commit: [u8; 20],
    pub changed_since: Option<Vec<String>>,
    pub entries: Vec<(String, [u8; 8])>,
    pub collector_fingerprint: [u8; 8],
    pub config_hash: u64,
    // New fields
    pub resolutions: Option<Vec<ResolutionCacheEntry>>,
    pub graph_bytes: Option<Vec<u8>>,
    pub extension_index: Option<Vec<(String, String)>>,
    pub topology_bytes: Option<Vec<u8>>,
    pub interner_strings: Option<Vec<String>>,
}
```

### Trait removal

The `FactsCache` trait is removed entirely. Its responsibilities are absorbed by:
- **Fact storage:** `BlobCache` trait (already exists)
- **Resolution/graph/topology/ext-index:** `ResolvedManifest` (loaded once per build)
- **OID snapshot:** `GitCache` methods (new)
- **Interner:** Reconstructed from facts during the build (no persistence)

`FlatFileCache` and `MemoryFactsCache` are deleted. Test code that currently uses `MemoryFactsCache` switches to:
- `RedbBlobStore` backed by a temp directory for blob cache tests
- In-memory `ResolvedManifest` construction for manifest-related tests

### Migration path

1. **Phase 1: Extend manifest with context-dependent caches.** Add resolution, graph, extension index, and topology to the manifest type and write them during manifest flush. The legacy system continues to work in parallel.

2. **Phase 2: Read context-dependent caches from manifests.** Modify `graph_builder.rs` to prefer manifest-based caches when available, falling back to legacy. Move OID snapshot to git-dir.

3. **Phase 3: Remove legacy system.** Delete `FactsCache` trait, `FlatFileCache`, `MemoryFactsCache`, and all `.filescope/` references. Update CLI, NAPI, and JNI entry points.

### What we lose (acceptable trade-offs)

1. ~~**Persisted interner optimization:**~~ Preserved — the interner string table is stored in the manifest and seeds `ConcurrentInterner` on warm starts, same as the FlatFileCache v2 behavior.

2. **Dirty-tree caching of context-dependent data:** Currently, resolution/graph/topology caches are written on every build (even dirty). With the new system, context-dependent caches are only written with manifests (clean tree only). Dirty builds lose incremental resolution caching across runs. Impact: moderate for developers who frequently run filescope with uncommitted changes. Mitigation: facts are still cached (blob store), and facts collection is the most expensive phase. Resolution and topology are comparatively fast (100-200ms combined).

3. **Per-worktree resolution cache warmth:** Currently each worktree has its own resolution cache tuned to its file set. With shared manifests, a worktree might load an ancestor manifest's resolutions and need to invalidate some. Impact: minimal -- the invalidation logic is fast and the surviving entries still provide value.

## Testing strategy

### Unit tests

- Manifest v2 round-trip: serialize/deserialize with all optional fields populated
- Manifest v2 backward compatibility: v1 manifests (without new fields) deserialize with `None` for new fields
- OID snapshot in git-dir: write/read round-trip in temp directory
- Resolution cache extraction from manifest: exact hit returns all entries, ancestor hit applies per-scope invalidation
- Graph cache extraction: exact hit + clean tree returns graph bytes, ancestor hit returns None
- Extension index extraction: exact hit returns entries, ancestor hit returns None
- Topology extraction: exact hit returns topology, ancestor hit with no pkg.json changes returns topology

### Integration tests

- Full build cycle: build in worktree A, check out different branch in worktree B, build in B -> B uses A's manifest as ancestor, applies correct invalidation
- Dirty tree: modify file, build -> blobs written, no manifest, context-dependent caches not cached
- Config change: change config between builds -> config_hash mismatch, all context-dependent caches invalidated

### Regression tests

- Verify no stale data: build, add a new file, build again -> extension index rebuilt (not served from stale cache)
- Verify no stale data: build, edit package.json, build again -> topology rebuilt, topology-dependent resolutions invalidated
