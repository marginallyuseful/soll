# Cache Consolidation Implementation Plan

**Brief:** `docs/briefs/25-cache-consolidation.md`
**Date:** 2026-04-11

## Overview

Consolidate all cache features from the legacy `.filescope/` per-worktree system into the git-aware `.git/filescope/` shared cache, then remove the legacy system entirely.

The plan follows type-first decomposition: types -> traits -> impl -> integration -> cleanup.

---

## Phase 1: Extend the Manifest with Context-Dependent Caches

### Task 1: Add context-dependent fields to `Manifest` and `ResolvedManifest` types

**Objective:** Extend the manifest data model to carry resolution, graph, extension index, and topology caches alongside the file entries.

**Crate:** `crates/store`

**Deliverables:**
1. Add `config_hash: u64` field to `Manifest`
2. Add `resolutions: Option<Vec<ResolutionCacheEntry>>` field to `Manifest`
3. Add `graph_bytes: Option<Vec<u8>>` field to `Manifest`
4. Add `extension_index: Option<Vec<(String, String)>>` field to `Manifest`
5. Add `topology_bytes: Option<Vec<u8>>` field to `Manifest`
6. Add `interner_strings: Option<Vec<String>>` field to `Manifest`
7. Bump `CACHE_SCHEMA_VERSION` to 2
8. Mirror new fields in `ResolvedManifest` (all `Option`)
9. Add `config_hash: u64` to `ResolvedManifest`

**Invalidation safety:** The schema_version bump ensures old manifests (v1) are rejected when the new code reads them. The `#[serde(default)]` attribute on new Option fields ensures forward compatibility if a v2 manifest is read by older code (it would fail the schema version check anyway).

**Tests:**
- Manifest round-trip with all fields populated
- Manifest round-trip with all new fields as `None` (minimal manifest)
- `ResolvedManifest` construction from `Manifest` preserves all fields
- Schema version mismatch rejects v1 manifests

**Files to modify:**
- `crates/store/src/types.rs` -- add fields to `Manifest` and `ResolvedManifest`

---

### Task 2: Update manifest read/write to propagate new fields

**Objective:** Ensure `write_manifest` and `resolve_manifest` correctly serialize and deserialize the extended manifest, and that `ResolvedManifest` carries the new data from disk through to callers.

**Crate:** `crates/store`

**Deliverables:**
1. Update `GitCache::write_manifest` signature to accept the new cache data (resolution entries, graph bytes, ext index entries, topology bytes, config hash)
2. Update `GitCache::resolve_manifest` to pass `config_hash` and propagate new fields from the deserialized `Manifest` into `ResolvedManifest`
3. Update `resolve_manifest` to validate `config_hash` (reject manifests with mismatched config hash)

**Invalidation safety:** Config hash validation in `resolve_manifest` prevents serving caches from a different config. The existing `collector_fingerprint` check prevents serving caches with a different collector set.

**Tests:**
- Write manifest with resolutions, read back, verify resolutions present in `ResolvedManifest`
- Write manifest with graph bytes, read back, verify graph bytes present
- Write manifest with config_hash=X, resolve with config_hash=Y -> rejected
- Write manifest with config_hash=X, resolve with config_hash=X -> accepted
- Ancestor manifest resolution propagates new fields correctly

**Files to modify:**
- `crates/store/src/git_cache.rs` -- update `write_manifest` and `resolve_manifest`

---

### Task 3: Move OID snapshot storage to the git-aware cache

**Objective:** Add OID snapshot read/write methods to `GitCache`, storing the snapshot in the worktree-specific git directory instead of `.filescope/`.

**Crate:** `crates/store`

**Deliverables:**
1. Add `GitCache::store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])])` method
2. Add `GitCache::load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>>` method
3. Store at `<worktree-git-dir>/filescope/oid-snapshot.bin`
4. Create the `filescope/` subdirectory in the worktree git-dir if it does not exist
5. Use the same binary format as `FlatFileCache::encode_oid_snapshot` / `decode_oid_snapshot`
6. Atomic write (temp + rename)

**Invalidation safety:** OID snapshots are inherently per-worktree. Storing them in the worktree-specific git directory ensures each worktree has its own snapshot. The binary format is unchanged.

**Tests:**
- Round-trip: store snapshot, load snapshot, verify entries match
- Load returns `None` when no snapshot file exists
- Store overwrites previous snapshot
- Works for both main worktree (`.git/filescope/`) and linked worktree (`.git/worktrees/<name>/filescope/`)

**Files to modify:**
- `crates/store/src/git_cache.rs` -- add methods, expose `git_dir` for snapshot path

---

## Phase 2: Wire `graph_builder.rs` to Read/Write Context-Dependent Caches via Manifests

### Task 4: Write context-dependent caches into manifests during flush

**Objective:** Modify the cache flush path in `graph_builder.rs` to package resolution, graph, extension index, and topology caches into the manifest write call.

**Crate:** `crates/cli`

**Deliverables:**
1. Pass resolution cache entries to `GitCache::write_manifest`
2. Pass serialized graph cache bytes to `GitCache::write_manifest`
3. Pass extension index entries to `GitCache::write_manifest`
4. Pass serialized topology bytes to `GitCache::write_manifest`
5. Pass config hash to `GitCache::write_manifest`
6. Pass interner strings (from `interner.into_parts()`) to `GitCache::write_manifest`
7. Write OID snapshot via `GitCache::store_oid_snapshot` instead of `FactsCache::store_oid_snapshot`
8. Keep writing to legacy cache in parallel (dual-write) for backward compatibility during migration

**Invalidation safety:** Manifests are only written when the tree is clean (`is_tree_clean()`), which is the same guard used today. The config hash and collector fingerprint are embedded in the manifest, preventing stale reads.

**Tests:**
- Integration test: build graph with git-aware cache enabled, verify manifest contains resolution entries
- Integration test: build graph with dirty tree, verify no manifest written but blobs are flushed
- Verify config hash in written manifest matches the pipeline config

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- update the manifest write section (around line 600)

---

### Task 5: Read topology and extension index from manifests

**Objective:** On a warm build, load topology and extension index from the resolved manifest instead of from the legacy cache. Fall back to recomputation when the manifest does not have them or when conditions invalidate them.

**Crate:** `crates/cli`

**Deliverables:**
1. When a resolved manifest is available with `topology_bytes`, deserialize and use it instead of calling `discover_topology_with_files`
2. On exact manifest hit: use topology directly
3. On ancestor hit: use topology only if no path in `changed_since` ends with `package.json`
4. When a resolved manifest is available with `extension_index`, use it instead of calling `build_extension_index`
5. On exact manifest hit: use extension index directly
6. On ancestor hit: do NOT use extension index (rebuild it -- cannot distinguish adds/removes from edits)
7. Fall back to legacy cache when git-aware cache returns `None`

**Invalidation safety:**
- Topology is only reused when no package.json changed (checked via `changed_since`)
- Extension index is only reused on exact hits (no file set changes possible)
- Both fall back to recomputation on any doubt

**Tests:**
- Exact manifest hit with topology: topology discovery skipped
- Ancestor manifest hit with no package.json changes: topology reused
- Ancestor manifest hit with package.json change: topology rebuilt
- Exact manifest hit with extension index: extension index build skipped
- Ancestor manifest hit: extension index rebuilt regardless

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- update topology and extension index sections

---

### Task 6: Read resolution cache from manifests

**Objective:** On a warm build, load the resolution cache from the resolved manifest and apply per-scope invalidation, replacing the legacy `load_and_invalidate_resolution_cache` path.

**Crate:** `crates/cli`

**Deliverables:**
1. Extract resolution entries from `ResolvedManifest.resolutions`
2. On exact manifest hit (clean tree): use all resolution entries without invalidation
3. On ancestor hit: apply per-scope invalidation using `changed_since` as the changed-file set
4. Detect topology changes by checking if any path in `changed_since` ends with `package.json`
5. Compute `changed_dirs` from `changed_since` for FileLocal/Core scope invalidation
6. Pass surviving entries to `FactsPipelineBuilder::with_pre_resolved`
7. Fall back to legacy path when git-aware manifest has no resolutions

**Invalidation safety:**
- Exact hits: resolution entries are valid by definition (same commit, clean tree)
- Ancestor hits: the per-scope invalidation logic is identical to the current `load_and_invalidate_resolution_cache` but uses `changed_since` instead of OID-based `changed_file_set`
- Config hash mismatch: handled in Task 2 (manifest rejected entirely)

**Tests:**
- Exact hit: all resolution entries passed to pipeline
- Ancestor hit with changed file in directory X: FileLocal entries for directory X invalidated
- Ancestor hit with package.json change: TopologyDependent entries invalidated
- Ancestor hit with any change: Global entries invalidated
- No manifest: falls back to legacy path

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- update resolution cache loading section

---

### Task 7: Read graph cache from manifests

**Objective:** On a warm build, attempt to load the graph cache from the manifest. Only use it on exact hits with a clean tree, or when content-hash verification confirms all changed files are unchanged in content.

**Crate:** `crates/cli`

**Deliverables:**
1. On exact manifest hit (clean tree, no OID changes): deserialize `graph_bytes` and return early (skip pipeline)
2. On exact manifest hit with OID changes: compute changed files, verify content hashes against blob store, use graph if all match
3. On ancestor hit: do NOT use graph cache (graph is all-or-nothing)
4. Validate that the graph's embedded invalidation key matches the current computation (file set + config + HEAD)
5. Fall back to legacy graph cache path when manifest has no graph bytes

**Invalidation safety:**
- Graph cache is only used when the file set, config, and HEAD are all verified to match
- Content-hash verification (the slow path) ensures correctness even when git metadata changed but file content did not
- Ancestor manifests never provide a graph cache

**Tests:**
- Exact hit, clean tree, no OID changes: graph cache used, pipeline skipped
- Exact hit, OID changes, all content hashes match: graph cache used
- Exact hit, OID changes, one content hash differs: graph cache NOT used
- Ancestor hit: graph cache NOT used (even if graph_bytes present)
- No graph_bytes in manifest: falls back to legacy

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- update graph cache check sections

---

### Task 7b: Seed interner from manifest on warm starts

**Objective:** When a resolved manifest carries `interner_strings`, use it to seed the `ConcurrentInterner` via `with_base_interner()`, preserving the ~520ms warm-start optimization from the FlatFileCache.

**Crate:** `crates/cli`

**Deliverables:**
1. Extract `interner_strings` from `ResolvedManifest`
2. Reconstruct an `Interner` from the strings via `Interner::from_parts()`
3. Pass to `FactsPipelineBuilder::with_base_interner(interner)`
4. Works on both exact and ancestor hits (interner is never stale)
5. Falls back to legacy `take_interner()` when manifest has no interner strings

**Invalidation safety:** The interner is never stale — an old interner just has extra strings (harmless) or is missing new strings (handled by `lookup_or_intern` fallback). Safe to use from ancestor manifests and across worktrees.

**Tests:**
- Manifest with interner_strings: pipeline receives base interner
- Manifest without interner_strings: pipeline starts with empty interner
- Ancestor manifest interner: pipeline works correctly (missing strings interned on demand)

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- wire interner from manifest to pipeline

---

### Task 8: Build `CacheValidator` from git-aware OID snapshot

**Objective:** Update the `build_cache_validator` function to load OID snapshots from `GitCache` when available, falling back to the legacy `FactsCache` path.

**Crate:** `crates/cli`

**Deliverables:**
1. Modify `build_cache_validator` to accept `Option<&GitCache>` in addition to `Option<Arc<dyn FactsCache>>`
2. Prefer `GitCache::load_oid_snapshot` when available
3. Fall back to `FactsCache::load_oid_snapshot` when git-aware cache is not available
4. Update all call sites

**Tests:**
- With git-aware cache: OID snapshot loaded from git-dir
- Without git-aware cache: OID snapshot loaded from legacy cache
- Neither available: returns `None` (cold start)

**Files to modify:**
- `crates/cli/src/graph_builder.rs` -- update `build_cache_validator` and call sites

---

## Phase 3: Remove Legacy System

### Task 9: Remove `FactsCache` trait and all implementations

**Objective:** Delete the `FactsCache` trait, `FlatFileCache`, and `MemoryFactsCache`. Remove all code paths that reference them.

**Crate:** `crates/store`, `crates/cli`, `crates/graph`, `crates/facts`, `crates/napi`, `crates/jni`

**Deliverables:**
1. Delete `crates/store/src/flat_file.rs`
2. Delete `crates/store/src/memory.rs`
3. Remove `FactsCache` trait from `crates/store/src/traits.rs`
4. Remove `FactsCache`-related methods from `traits.rs` (resolution, graph, topology, ext-index, OID snapshot, interner)
5. Update `crates/store/src/lib.rs` to remove `flat_file` and `memory` modules
6. Remove `cache: Option<Arc<dyn FactsCache>>` from `GraphBuildOptions`
7. Remove all legacy cache paths from `graph_builder.rs` (the git-aware paths from Tasks 4-8 are now the only paths)
8. Remove `with_cache` and `with_base_interner` from `FactsPipelineBuilder` (facts are served exclusively via `BlobCache` + `ResolvedManifest`)
9. Update `crates/napi/src/graph_api.rs` to remove `.filescope/cache.bin` opening
10. Update `crates/jni/src/lib.rs` to remove `.filescope/cache.bin` opening
11. Update `crates/cli/src/main.rs` to remove `.filescope/cache.bin` opening
12. Remove `take_interner` from the cache flow (interner is always built fresh from facts)

**Invalidation safety:** This task only removes code. By this point, all cache functionality is served by the git-aware system (Tasks 1-8). The legacy paths are dead code.

**Tests:**
- `cargo xtask verify` passes (no compilation errors from removed types)
- All existing tests pass (or are updated to use the new API)
- Grep for `.filescope` in Rust source -- zero hits
- Grep for `FlatFileCache` -- zero hits
- Grep for `MemoryFactsCache` -- zero hits
- Grep for `FactsCache` (the trait) -- zero hits

**Files to modify/delete:**
- Delete: `crates/store/src/flat_file.rs`, `crates/store/src/memory.rs`
- Modify: `crates/store/src/traits.rs`, `crates/store/src/lib.rs`
- Modify: `crates/cli/src/graph_builder.rs`, `crates/cli/src/main.rs`
- Modify: `crates/napi/src/graph_api.rs`, `crates/jni/src/lib.rs`
- Modify: `crates/graph/src/facts_pipeline.rs`
- Modify: `crates/facts/src/collection.rs`

---

### Task 10: Remove legacy cache types from `types.rs`

**Objective:** Remove types that only existed to support the legacy flat-file cache format.

**Crate:** `crates/store`

**Deliverables:**
1. Remove `CacheFile`, `CacheFileEntry` types (flat-file format)
2. Remove `CACHE_FILE_MAGIC`, `CACHE_FILE_VERSION` constants
3. Remove all `Compact*` types (`CompactCachedFileFact`, `CompactCachedImportRecord`, etc.) -- these are the v2 flat-file format types
4. Keep `CachedFileFact` and friends (used by the blob store)
5. Keep `ResolutionCacheFile`, `ResolutionCacheEntry`, `CachedResolution` (used in manifest)
6. Keep `GraphCacheFile` and sub-types (serialized into manifest)
7. Keep `ExtensionIndexCacheFile` (may be reused or flattened)
8. Keep `TopologyCacheFile` (may be reused or flattened)
9. Keep `Manifest`, `ResolvedManifest`, `Pack` and related types

**Tests:**
- `cargo xtask verify` passes
- No unused type warnings

**Files to modify:**
- `crates/store/src/types.rs`

---

### Task 11: Update `FactsPipelineBuilder` to remove legacy cache dependency

**Objective:** Remove `FactsCache` from the pipeline builder. Facts collection should exclusively use `BlobCache` + `ResolvedManifest`.

**Crate:** `crates/graph`, `crates/facts`

**Deliverables:**
1. Remove `with_cache(Arc<dyn FactsCache>)` from `FactsPipelineBuilder`
2. Remove `with_base_interner(Interner)` from `FactsPipelineBuilder` (no longer seeded from cache)
3. Update `CollectFactsContext` to remove `cache: Option<&Arc<dyn FactsCache>>` field
4. Update `collect_facts` to remove all legacy cache paths (tier-1/tier-2 via FactsCache)
5. The existing `blob_cache` + `resolved_manifest` fields in `CollectFactsContext` become the only cache path
6. Update `PipelineInput` if it carries legacy cache references

**Tests:**
- Facts collection with blob cache + resolved manifest works as before
- Facts collection without any cache works (cold start)
- Pipeline builds graph correctly with only blob cache

**Files to modify:**
- `crates/graph/src/facts_pipeline.rs`
- `crates/facts/src/collection.rs`

---

### Task 12: Clean up test infrastructure

**Objective:** Update tests across all crates that used `MemoryFactsCache` or `FlatFileCache` to use the new cache API.

**Crate:** Multiple

**Deliverables:**
1. Find all test files that reference `MemoryFactsCache` and update them
2. Find all test files that reference `FlatFileCache` and update them
3. Create test helper for constructing a `GitCache` backed by a temp directory (if not already present)
4. Create test helper for constructing a `ResolvedManifest` from test data
5. Ensure all tests pass with `cargo xtask verify`

**Tests:**
- All existing test scenarios produce the same results
- No references to removed types in test code

**Files to modify:**
- Various test files across crates (to be identified by grepping for `MemoryFactsCache` and `FlatFileCache`)

---

## Phase 4: Post-Migration Cleanup

### Task 13: Remove `.filescope/` directory references and add deprecation

**Objective:** Remove all remaining references to the `.filescope/` directory. Add a one-time migration that deletes `.filescope/` if it exists (best-effort cleanup).

**Crate:** `crates/cli`

**Deliverables:**
1. Grep for all remaining `.filescope` references in the codebase and remove them
2. Add a one-time cleanup in the CLI entry point: if `.filescope/` exists at the workspace root, delete it (best-effort, ignore errors)
3. Remove `.filescope` from `.gitignore` if present
4. Update any documentation referencing `.filescope/`

**Tests:**
- `.filescope/` directory is deleted on first run after migration
- Missing `.filescope/` directory does not cause errors

**Files to modify:**
- `crates/cli/src/main.rs` -- add cleanup
- `.gitignore` -- update if needed
- Documentation files as needed

---

## Task dependency graph

```
Task 1 (manifest types)
  |
  v
Task 2 (manifest read/write)
  |
  +---> Task 3 (OID snapshot in git-dir)
  |       |
  v       v
Task 4 (write caches to manifest) ---> Task 5 (read topology/ext-index)
  |                                       |
  +---> Task 6 (read resolution)          |
  |       |                               |
  +---> Task 7 (read graph)              |
  |       |                               |
  +---> Task 8 (OID from git cache)      |
          |       |       |               |
          v       v       v               v
        Task 9 (remove FactsCache trait + impls)
          |
          v
        Task 10 (remove legacy types)
          |
          v
        Task 11 (update pipeline builder)
          |
          v
        Task 12 (clean up tests)
          |
          v
        Task 13 (remove .filescope/ references)
```

**Parallelizable groups:**
- Tasks 5, 6, 7, 8 can run in parallel (all read from manifest, independent cache types)
- Tasks 9 and 10 can run in parallel (type removal + impl removal)
- Tasks 11 and 12 are sequential (11 changes the API, 12 updates tests)

## Risk assessment

**Risk: Manifest size bloat.** The manifest grows from ~1MB compressed to ~3-5MB compressed. Mitigation: this is still small; manifest reads are not in any hot loop.

**Risk: Loss of dirty-tree resolution caching.** Developers running filescope with uncommitted changes will not get resolution cache warmth between runs. Mitigation: facts caching (the most expensive phase) still works via blob store. Resolution/topology are 100-200ms -- acceptable for interactive use.

**Risk: Backward incompatibility.** Bumping the manifest schema version means all existing manifests are invalidated. Mitigation: the first build after upgrading does a cold start (no manifest hit), then writes a v2 manifest. Subsequent builds are warm.

**Risk: Large graph serialization in manifests.** Graph caches for very large repos (100K+ files) could be >50MB. Mitigation: the graph is already serialized today; we just move where it is stored. Zstd compression is very effective.
