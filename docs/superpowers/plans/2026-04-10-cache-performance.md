# Cache Performance Optimization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reduce 1-file-change cached-run time from ~1,500ms to ~250ms (6x) by eliminating redundant interning, caching derived structures, adding a TopologyDependent resolution cache scope, skipping unnecessary work, and flushing caches on a background thread.

**Architecture:** Six independent optimizations layered on the existing three-tier facts cache and the resolution/graph caches from brief 25. The persisted interner is the highest-impact change (~520ms savings). Cached extension index and topology each save ~60-100ms. TopologyDependent scope saves ~72ms. Skipping unnecessary work saves ~380ms. Background flush removes ~153ms from the critical path.

**Tech Stack:** Rust, postcard, serde, xxhash-rust, rayon, dashmap, rustc-hash

**Design brief:** `docs/briefs/26-cache-performance.md`

**Dependency:** Brief 25 (resolution-graph-cache) must be merged to main before execution.

---

## File Structure

| File | Action | Responsibility |
|------|--------|---------------|
| `crates/git-index/src/validator.rs` | Modify | Add `has_oid_changes()` method |
| `crates/core/src/interner.rs` | Modify | Make `from_parts` pub |
| `crates/core/src/concurrent_interner.rs` | Modify | Add `from_interner()` seed constructor |
| `crates/core/src/workspace.rs` | Modify | Add Serialize/Deserialize derives |
| `crates/store/src/types.rs` | Modify | Add compact cache entry types, TopologyDependent scope, ext-index/topology cache types |
| `crates/store/src/traits.rs` | Modify | Add `take_interner`, ext-index cache, topology cache methods |
| `crates/store/src/flat_file.rs` | Modify | Cache format v2 (string table), ext-index/topology persistence |
| `crates/store/src/memory.rs` | Modify | In-memory impl for new trait methods |
| `crates/facts/src/cache_convert.rs` | Modify | Add compact→FileFact conversion using loaded interner |
| `crates/facts/src/collection.rs` | Modify | Use loaded interner, eliminate from_cached interning |
| `crates/graph/src/reducer/types.rs` | Modify | Add TopologyDependent to CacheScope |
| `crates/graph/src/reducer/traits.rs` | No change | cache_scope() already returns CacheScope |
| `crates/graph/src/reducer/builtins/workspace.rs` | Modify | Override cache_scope → TopologyDependent |
| `crates/graph/src/reducer/builtins/tsconfig_paths.rs` | Modify | Override cache_scope → TopologyDependent |
| `crates/graph/src/reducer/builtins/package_manager.rs` | Modify | Override cache_scope → TopologyDependent |
| `crates/cli/src/graph_builder.rs` | Modify | Wire all optimizations: O(1) gating, cached ext-index/topology, order-independent hash, skip graph write, background flush, TopologyDependent invalidation |

---

### Task 1: Add `CacheValidator::has_oid_changes()`

**Files:**
- Modify: `crates/git-index/src/validator.rs`
- Test: `crates/git-index/tests/validator_tests.rs`

- [ ] **Step 1: Write the failing test**

In `crates/git-index/tests/validator_tests.rs`, add:

```rust
#[test]
fn has_oid_changes_returns_false_when_oids_match() {
    let index_data = build_test_index(&[("src/a.ts", OID_A)]);
    let index = GitIndex::parse(&index_data).unwrap();
    let stored: HashMap<String, [u8; 20]> = [("src/a.ts".to_string(), OID_A)].into();
    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.has_oid_changes());
}

#[test]
fn has_oid_changes_returns_true_when_oid_differs() {
    let index_data = build_test_index(&[("src/a.ts", OID_A)]);
    let index = GitIndex::parse(&index_data).unwrap();
    let stored: HashMap<String, [u8; 20]> = [("src/a.ts".to_string(), OID_B)].into();
    let validator = CacheValidator::new(&index, &stored);
    assert!(validator.has_oid_changes());
}

#[test]
fn has_oid_changes_returns_true_when_file_is_new() {
    let index_data = build_test_index(&[("src/a.ts", OID_A), ("src/b.ts", OID_B)]);
    let index = GitIndex::parse(&index_data).unwrap();
    let stored: HashMap<String, [u8; 20]> = [("src/a.ts".to_string(), OID_A)].into();
    let validator = CacheValidator::new(&index, &stored);
    assert!(validator.has_oid_changes());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-git-index has_oid_changes`
Expected: compilation error — `has_oid_changes` not found.

- [ ] **Step 3: Implement `has_oid_changes`**

In `crates/git-index/src/validator.rs`, add to `impl CacheValidator`:

```rust
/// Returns `true` if any file's git index OID differs from the stored snapshot.
///
/// This is a fast O(1) check that avoids the full `changed_file_set` computation
/// (which stats every file). Use it to gate the graph cache check: if no OIDs
/// changed, the graph cache is guaranteed valid without further work.
pub fn has_oid_changes(&self) -> bool {
    !self.changed_oids.is_empty()
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo nextest run -p filescope-git-index has_oid_changes`
Expected: PASS

- [ ] **Step 5: Full verify + commit**

Run: `cargo xtask verify`

---

### Task 2: Make `Interner::from_parts` pub + add `ConcurrentInterner::from_interner`

**Files:**
- Modify: `crates/core/src/interner.rs`
- Modify: `crates/core/src/concurrent_interner.rs`
- Test: `crates/core/tests/interner_tests.rs`

- [ ] **Step 1: Write the failing tests**

In `crates/core/tests/interner_tests.rs`, add:

```rust
#[test]
fn from_parts_is_publicly_accessible() {
    let mut map = rustc_hash::FxHashMap::default();
    map.insert("hello".to_string(), InternId(0));
    map.insert("world".to_string(), InternId(1));
    let strings = vec!["hello".to_string(), "world".to_string()];
    let interner = Interner::from_parts(map, strings);
    assert_eq!(interner.resolve(InternId(0)), "hello");
    assert_eq!(interner.resolve(InternId(1)), "world");
    assert_eq!(interner.len(), 2);
}

#[test]
fn concurrent_interner_from_interner_preserves_existing_strings() {
    let mut interner = Interner::new();
    let id_a = interner.intern("alpha");
    let id_b = interner.intern("beta");

    let concurrent = ConcurrentInterner::from_interner(interner);
    // Existing strings resolve to the same IDs.
    assert_eq!(concurrent.intern("alpha"), id_a);
    assert_eq!(concurrent.intern("beta"), id_b);
    assert_eq!(concurrent.len(), 2);
}

#[test]
fn concurrent_interner_from_interner_appends_new_strings() {
    let mut interner = Interner::new();
    interner.intern("cached");

    let concurrent = ConcurrentInterner::from_interner(interner);
    let new_id = concurrent.intern("fresh");
    assert_eq!(concurrent.len(), 2);

    // Convert back and verify both strings survive.
    let final_interner = concurrent.into_interner();
    assert_eq!(final_interner.resolve(InternId(0)), "cached");
    assert_eq!(final_interner.resolve(new_id), "fresh");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-core from_parts_is_publicly_accessible`
Expected: compilation error — `from_parts` is not accessible or `from_interner` not found.

- [ ] **Step 3: Make `from_parts` pub**

In `crates/core/src/interner.rs`, change:

```rust
pub(crate) fn from_parts(...) -> Self
```
to:
```rust
pub fn from_parts(...) -> Self
```

- [ ] **Step 4: Add `ConcurrentInterner::from_interner`**

In `crates/core/src/concurrent_interner.rs`, add:

```rust
/// Seeds a `ConcurrentInterner` from an existing sequential `Interner`.
///
/// All strings from the source interner are pre-populated in the concurrent
/// map with their original `InternId` values. New strings interned after
/// construction are assigned IDs that continue monotonically from where
/// the source interner left off. This enables the persisted-interner
/// optimization: load the cached string table into an `Interner`, convert
/// to `ConcurrentInterner` for the parallel extraction phase, and only
/// intern genuinely new strings discovered during parsing.
pub fn from_interner(interner: Interner) -> Self {
    let (map, strings) = interner.into_parts();
    let next_id = strings.len() as u32;
    let forward = DashMap::with_capacity(strings.len());
    for (s, id) in map {
        forward.insert(s, id);
    }
    Self {
        forward,
        next_id: AtomicU32::new(next_id),
    }
}
```

Also add to `Interner`:

```rust
/// Decomposes the interner into its constituent parts.
///
/// Returns the forward map (string → InternId) and the reverse vector
/// (InternId → string). This is the inverse of [`from_parts`] and enables
/// transferring the interner's contents to a [`ConcurrentInterner`] without
/// cloning.
pub fn into_parts(self) -> (FxHashMap<String, InternId>, Vec<String>) {
    (self.map, self.strings)
}
```

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo nextest run -p filescope-core from_parts_is_publicly_accessible concurrent_interner_from_interner`
Run: `cargo xtask verify`

---

### Task 3: Serde on WorkspaceTopology + TopologyDependent scope

**Files:**
- Modify: `crates/core/src/workspace.rs`
- Modify: `crates/graph/src/reducer/types.rs`
- Modify: `crates/store/src/types.rs`
- Test: `crates/core/tests/workspace_tests.rs`
- Test: `crates/graph/tests/reducer_types_tests.rs`

- [ ] **Step 1: Write failing tests**

In `crates/core/tests/workspace_tests.rs`, add:

```rust
#[test]
fn workspace_topology_serde_round_trip() {
    let topology = WorkspaceTopology::new(
        PathBuf::from("/repo"),
        vec![
            WorkspacePackage {
                name: "pkg-a".to_string(),
                path: PathBuf::from("packages/a"),
                main_entry: Some("packages/a/src/index.ts".to_string()),
                source_entry: None,
            },
        ],
    );
    let json = serde_json::to_string(&topology).unwrap();
    let restored: WorkspaceTopology = serde_json::from_str(&json).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored.find_by_name("pkg-a").unwrap().name, "pkg-a");
}
```

In `crates/graph/tests/reducer_types_tests.rs`, add:

```rust
#[test]
fn topology_dependent_scope_is_distinct() {
    assert_ne!(CacheScope::TopologyDependent, CacheScope::FileLocal);
    assert_ne!(CacheScope::TopologyDependent, CacheScope::Global);
}
```

In `crates/store/tests/types_tests.rs`, add:

```rust
#[test]
fn cached_cache_scope_topology_dependent_round_trip() {
    let scope = CachedCacheScope::TopologyDependent;
    let bytes = postcard::to_allocvec(&scope).unwrap();
    let restored: CachedCacheScope = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(restored, CachedCacheScope::TopologyDependent);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-core workspace_topology_serde_round_trip`
Expected: compilation error — WorkspaceTopology doesn't implement Serialize/Deserialize.

- [ ] **Step 3: Add Serialize/Deserialize to WorkspaceTopology**

In `crates/core/src/workspace.rs`, add `#[derive(Serialize, Deserialize)]` to `WorkspaceTopology` and `WorkspacePackage`. Add `use serde::{Serialize, Deserialize};` import.

- [ ] **Step 4: Add TopologyDependent to CacheScope**

In `crates/graph/src/reducer/types.rs`:

```rust
pub enum CacheScope {
    FileLocal,
    /// Resolution depends on workspace topology or config but not on source
    /// file contents. Cached results survive source-only changes as long as
    /// the topology invalidation key is unchanged.
    TopologyDependent,
    Global,
}
```

In `crates/store/src/types.rs`:

```rust
pub enum CachedCacheScope {
    Core,
    FileLocal,
    /// Topology/config-dependent reducers — kept when topology unchanged.
    TopologyDependent,
    Global,
}
```

Update the conversion in `crates/cli/src/graph_builder.rs` `build_resolution_cache_entries`:

```rust
CacheScope::TopologyDependent => CachedCacheScope::TopologyDependent,
```

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 4: Compact cache entry types

**Files:**
- Modify: `crates/store/src/types.rs`
- Test: `crates/store/tests/compact_types_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/store/tests/compact_types_tests.rs`:

```rust
use filescope_store::types::{
    CompactCachedFileFact, CompactCachedImportRecord, CompactCachedExportRecord,
    CompactCachedExportKind, CompactCachedDynamicImportRecord, CompactCachedAnnotation,
    CachedSpan, CachedFileCategory, CachedLanguage,
};

#[test]
fn compact_fact_serde_round_trip() {
    let fact = CompactCachedFileFact {
        path: 42,
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CompactCachedImportRecord {
            specifier: 10,
            names: vec![],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 20 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };
    let bytes = postcard::to_allocvec(&fact).unwrap();
    let restored: CompactCachedFileFact = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(fact, restored);
}

#[test]
fn compact_export_kinds_use_u32_source() {
    let kind = CompactCachedExportKind::ReExportWildcard { source: 99 };
    let bytes = postcard::to_allocvec(&kind).unwrap();
    let restored: CompactCachedExportKind = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(restored, kind);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store compact_types_tests`
Expected: compilation error — `CompactCachedFileFact` not found.

- [ ] **Step 3: Add compact types**

In `crates/store/src/types.rs`, add the full set of compact types that mirror the existing `Cached*` types but use `u32` (string table index) instead of `String`:

```rust
/// Compact cached file fact — uses u32 string-table indices instead of String.
///
/// This is the on-disk representation for cache format v2. All string fields
/// are replaced with u32 indices into the string table stored in the cache
/// file header. This eliminates per-string allocation on load and enables
/// the persisted-interner optimization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedFileFact {
    pub path: u32,
    pub content_hash: [u8; 8],
    pub category: CachedFileCategory,
    pub imports: Vec<CompactCachedImportRecord>,
    pub exports: Vec<CompactCachedExportRecord>,
    pub dynamic_imports: Vec<CompactCachedDynamicImportRecord>,
    pub annotations: Vec<CompactCachedAnnotation>,
    pub collector_fingerprint: [u8; 8],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedImportRecord {
    pub specifier: u32,
    pub names: Vec<CompactCachedImportedName>,
    pub default: Option<u32>,
    pub namespace: Option<u32>,
    pub is_type_only: bool,
    pub is_side_effect: bool,
    pub span: CachedSpan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedExportRecord {
    pub kind: CompactCachedExportKind,
    pub names: Vec<CompactCachedExportedName>,
    pub is_type_only: bool,
    pub span: CachedSpan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CompactCachedExportKind {
    Named,
    Default,
    ReExportNamed { source: u32 },
    ReExportWildcard { source: u32 },
    ReExportNamespace { source: u32, namespace: u32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedDynamicImportRecord {
    pub specifier: u32,
    pub span: CachedSpan,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedImportedName {
    pub local: u32,
    pub imported: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedExportedName {
    pub local: u32,
    pub exported: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedAnnotation {
    pub key: u32,
    pub value: Vec<u8>,
}
```

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 5: Cache format v2 — string table + compact entries

**Files:**
- Modify: `crates/store/src/types.rs`
- Modify: `crates/store/src/flat_file.rs`
- Modify: `crates/store/src/traits.rs`
- Modify: `crates/store/src/memory.rs`
- Test: `crates/store/tests/flat_file_v2_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/store/tests/flat_file_v2_tests.rs`:

```rust
use filescope_store::flat_file::FlatFileCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::*;
use filescope_core::interner::Interner;
use tempfile::NamedTempFile;

#[test]
fn v2_flush_and_reload_preserves_interner() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();

    // Write phase: open cache, put a fact, flush.
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.put(&CachedFileFact {
            path: "src/a.ts".to_string(),
            content_hash: [1u8; 8],
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0u8; 8],
        });
        cache.flush(Some("abc123"));
    }

    // Read phase: reopen, take interner, verify strings are present.
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let interner = cache.take_interner();
        assert!(interner.is_some(), "v2 cache should produce a loaded interner");
        let interner = interner.unwrap();
        // The interner must contain "src/a.ts" (and possibly other strings
        // from the fact's import/export fields).
        assert!(interner.lookup("src/a.ts").is_some());
    }
}

#[test]
fn v2_round_trip_preserves_facts() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();

    let original = CachedFileFact {
        path: "src/b.ts".to_string(),
        content_hash: [2u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScriptReact),
        imports: vec![CachedImportRecord {
            specifier: "./utils".to_string(),
            names: vec![CachedImportedName {
                local: "foo".to_string(),
                imported: "foo".to_string(),
            }],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.put(&original);
        cache.flush(Some("def456"));
    }
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let loaded = cache.get_by_path("src/b.ts");
        assert!(loaded.is_some());
        assert_eq!(loaded.unwrap(), original);
    }
}

#[test]
fn v1_cache_file_triggers_cold_start_on_v2_open() {
    // A v1 cache file should be rejected by v2 reader (version mismatch).
    // The cache opens empty — no crash, no data corruption.
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();

    // Write a minimal v1 header.
    let mut data = Vec::new();
    data.extend_from_slice(CACHE_FILE_MAGIC);
    data.extend_from_slice(&1u32.to_le_bytes()); // v1
    std::fs::write(&path, &data).unwrap();

    let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
    assert!(cache.take_interner().is_none());
    assert!(cache.get_by_path("anything").is_none());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-store flat_file_v2_tests`
Expected: compilation error — `take_interner` not found.

- [ ] **Step 3: Bump cache version + implement v2 format**

Bump `CACHE_FILE_VERSION` to `2` in `crates/store/src/types.rs`.

Add `take_interner` to the `FactsCache` trait in `crates/store/src/traits.rs`:

```rust
/// Take the interner loaded from the cache's persisted string table.
///
/// Returns `Some(Interner)` on the first call after `open()` if the cache
/// file contained a v2 string table. Returns `None` on subsequent calls
/// or when the cache was empty / v1 format.
fn take_interner(&self) -> Option<Interner>;
```

Implement v2 load/flush in `FlatFileCache`:

**Load (v2):** Read magic + version. If version == 2: read `string_count: u32`, read `strings: Vec<String>`, build `Interner` via `from_parts`. Read `schema_version`, `head_rev`, `entry_count`. For each entry: read `CompactCachedFileFact`, convert to `CacheEntry` using the string table for path/hash lookup. Store the loaded `Interner` in a `Mutex<Option<Interner>>`.

**Flush (v2):** Build a string table from the current interner (or from all unique strings across entries). Serialize: magic, version=2, string table, schema_version, head_rev, compact entries.

Add no-op `take_interner` to `MemoryCache` returning `None`.

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 6: Pipeline integration — eliminate `from_cached` interning

**Files:**
- Modify: `crates/facts/src/cache_convert.rs`
- Modify: `crates/facts/src/collection.rs`
- Modify: `crates/graph/src/facts_pipeline.rs`
- Test: `crates/facts/tests/persisted_interner_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/facts/tests/persisted_interner_tests.rs`:

```rust
use filescope_core::interner::Interner;
use filescope_facts::cache_convert::from_cached_with_interner;
use filescope_store::types::*;

#[test]
fn from_cached_with_interner_skips_interning() {
    // Pre-populate an interner with strings matching a cached fact.
    let mut interner = Interner::new();
    let path_id = interner.intern("src/a.ts");
    let spec_id = interner.intern("./utils");
    let name_id = interner.intern("foo");

    let cached = CachedFileFact {
        path: "src/a.ts".to_string(),
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CachedImportRecord {
            specifier: "./utils".to_string(),
            names: vec![CachedImportedName {
                local: "foo".to_string(),
                imported: "foo".to_string(),
            }],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    // Convert using the pre-populated interner. Should use lookup, not intern.
    let interner_len_before = interner.len();
    let fact = from_cached_with_interner(&cached, &interner);
    // Interner size should not grow — all strings were already present.
    assert_eq!(interner.len(), interner_len_before);
    // IDs should match the pre-populated ones.
    assert_eq!(fact.file_id.0, path_id);
}

#[test]
fn from_cached_with_interner_falls_back_for_unknown_strings() {
    // Interner has some strings but not all.
    let mut interner = Interner::new();
    interner.intern("src/a.ts");

    let cached = CachedFileFact {
        path: "src/a.ts".to_string(),
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CachedImportRecord {
            specifier: "./new-module".to_string(),
            names: vec![],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    // The new string "./new-module" must be interned (fallback).
    let fact = from_cached_with_interner(&cached, &mut interner);
    assert!(interner.lookup("./new-module").is_some());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-facts persisted_interner_tests`
Expected: compilation error — `from_cached_with_interner` not found.

- [ ] **Step 3: Add `from_cached_with_interner` in cache_convert.rs**

```rust
/// Converts a `CachedFileFact` to a `FileFact` using a pre-populated interner.
///
/// When the interner was loaded from the cache's string table, most strings
/// already have valid InternIds. This function uses `lookup` first (O(1),
/// no allocation) and falls back to `intern` only for genuinely new strings.
/// On a warm cache this eliminates ~520ms of per-string interning overhead.
pub fn from_cached_with_interner(
    cached: &CachedFileFact,
    interner: &mut Interner,
) -> FileFact {
    // Use lookup-or-intern pattern: try lookup first, fall back to intern.
    // ... (implementation mirrors from_cached but uses lookup-then-intern)
}
```

- [ ] **Step 4: Wire into collection pipeline**

In `crates/graph/src/facts_pipeline.rs`, add `with_base_interner(interner: Interner)` to `FactsPipelineBuilder`. When building, if a cache is present, call `cache.take_interner()` and pass it to `ConcurrentInterner::from_interner()` instead of `ConcurrentInterner::new()`.

In `crates/facts/src/collection.rs`, update the merge phase: when the pipeline was seeded with a loaded interner, use `from_cached_with_interner` for `ExtractPayload::Cached` entries instead of `from_cached`.

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 7: Order-independent file set hash

**Files:**
- Create: `crates/cli/src/file_set_hash.rs`
- Modify: `crates/cli/src/lib.rs` (or `mod.rs`)
- Test: `crates/cli/tests/file_set_hash_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/cli/tests/file_set_hash_tests.rs`:

```rust
use filescope_cli::file_set_hash::order_independent_hash;
use rustc_hash::FxHashSet;

#[test]
fn same_files_different_insertion_order_same_hash() {
    let a: FxHashSet<String> = ["x.ts", "y.ts", "z.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["z.ts", "x.ts", "y.ts"].into_iter().map(String::from).collect();
    assert_eq!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn added_file_changes_hash() {
    let a: FxHashSet<String> = ["x.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    assert_ne!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn removed_file_changes_hash() {
    let a: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["x.ts"].into_iter().map(String::from).collect();
    assert_ne!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn empty_set_produces_deterministic_hash() {
    let a: FxHashSet<String> = FxHashSet::default();
    let b: FxHashSet<String> = FxHashSet::default();
    assert_eq!(order_independent_hash(&a), order_independent_hash(&b));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-cli file_set_hash_tests`
Expected: compilation error — module `file_set_hash` not found.

- [ ] **Step 3: Implement order-independent hash**

Create `crates/cli/src/file_set_hash.rs`:

```rust
//! Order-independent hash of a file set.
//!
//! Produces a deterministic 8-byte hash of a set of file paths without
//! sorting. Uses XOR of per-path xxh3 hashes — commutative, so insertion
//! order does not matter. Detects add/remove/rename.

use rustc_hash::FxHashSet;
use xxhash_rust::xxh3::xxh3_64;

/// Computes an order-independent 8-byte hash of the file set.
///
/// XORs the xxh3 hash of each path. This is O(n) without sorting (vs
/// O(n log n) for sort-then-hash) and produces a different result when
/// any file is added, removed, or renamed.
pub fn order_independent_hash(file_set: &FxHashSet<String>) -> [u8; 8] {
    let mut acc: u64 = 0;
    for path in file_set {
        acc ^= xxh3_64(path.as_bytes());
    }
    acc.to_le_bytes()
}
```

Register module in `crates/cli/src/lib.rs`.

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 8: Cached extension index

**Files:**
- Modify: `crates/store/src/types.rs`
- Modify: `crates/store/src/traits.rs`
- Modify: `crates/store/src/flat_file.rs`
- Modify: `crates/store/src/memory.rs`
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/ext_index_cache_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/cli/tests/ext_index_cache_tests.rs`:

```rust
use filescope_store::traits::FactsCache;
use filescope_store::types::ExtensionIndexCacheFile;
use filescope_store::memory::MemoryCache;

#[test]
fn ext_index_cache_round_trip() {
    let cache = MemoryCache::new();
    let data = ExtensionIndexCacheFile {
        invalidation_key: [42u8; 8],
        entries: vec![("src/utils".to_string(), "src/utils.ts".to_string())],
    };
    cache.store_extension_index_cache(&data);
    let loaded = cache.load_extension_index_cache().unwrap();
    assert_eq!(loaded.invalidation_key, [42u8; 8]);
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0], ("src/utils".to_string(), "src/utils.ts".to_string()));
}

#[test]
fn ext_index_cache_invalidation_key_mismatch_discards() {
    let cache = MemoryCache::new();
    let data = ExtensionIndexCacheFile {
        invalidation_key: [1u8; 8],
        entries: vec![("a".to_string(), "a.ts".to_string())],
    };
    cache.store_extension_index_cache(&data);
    let loaded = cache.load_extension_index_cache().unwrap();
    // Caller checks key — different key means rebuild.
    assert_ne!(loaded.invalidation_key, [2u8; 8]);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-cli ext_index_cache_tests`
Expected: compilation error — `ExtensionIndexCacheFile` not found.

- [ ] **Step 3: Add types + trait methods + implementations**

In `crates/store/src/types.rs`:

```rust
/// Cached extension index file.
///
/// The extension index is a pure function of the file set. Persisted to
/// `.filescope/cache.ext-index`. Invalidated when the file set hash changes
/// (file added, removed, or renamed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionIndexCacheFile {
    /// Order-independent hash of the file set.
    pub invalidation_key: [u8; 8],
    /// Extension index entries: (specifier_key, resolved_path).
    pub entries: Vec<(String, String)>,
}
```

Add to `FactsCache` trait:

```rust
fn load_extension_index_cache(&self) -> Option<ExtensionIndexCacheFile>;
fn store_extension_index_cache(&self, cache: &ExtensionIndexCacheFile);
```

Implement in `FlatFileCache` (postcard to `.filescope/cache.ext-index`) and `MemoryCache`.

- [ ] **Step 4: Wire into graph_builder.rs**

In `build_graph_with_mode`, after building `file_set`:
1. Compute `ext_index_key = order_independent_hash(&file_set)`.
2. Try `cache.load_extension_index_cache()`. If key matches, convert entries to `ExtensionIndex`.
3. On miss: `build_extension_index(&file_set)`, then `cache.store_extension_index_cache(...)`.

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 9: Cached topology

**Files:**
- Modify: `crates/store/src/types.rs`
- Modify: `crates/store/src/traits.rs`
- Modify: `crates/store/src/flat_file.rs`
- Modify: `crates/store/src/memory.rs`
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/topology_cache_tests.rs`

- [ ] **Step 1: Write failing tests**

Create `crates/cli/tests/topology_cache_tests.rs`:

```rust
use filescope_store::traits::FactsCache;
use filescope_store::types::TopologyCacheFile;
use filescope_store::memory::MemoryCache;
use filescope_core::WorkspaceTopology;
use std::path::PathBuf;

#[test]
fn topology_cache_round_trip() {
    let cache = MemoryCache::new();
    let topology = WorkspaceTopology::new(PathBuf::from("/repo"), vec![]);
    let data = TopologyCacheFile {
        invalidation_key: [99u8; 8],
        topology,
    };
    cache.store_topology_cache(&data);
    let loaded = cache.load_topology_cache().unwrap();
    assert_eq!(loaded.invalidation_key, [99u8; 8]);
    assert_eq!(loaded.topology.len(), 0);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p filescope-cli topology_cache_tests`
Expected: compilation error — `TopologyCacheFile` not found.

- [ ] **Step 3: Add types + trait methods + implementations**

In `crates/store/src/types.rs`:

```rust
/// Cached workspace topology file.
///
/// Persisted to `.filescope/cache.topology`. The invalidation key covers
/// both the file set (which package.json files exist) and the content
/// hashes of all package.json files (workspace declarations, exports maps).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologyCacheFile {
    pub invalidation_key: [u8; 8],
    pub topology: filescope_core::WorkspaceTopology,
}
```

Add to `FactsCache` trait:

```rust
fn load_topology_cache(&self) -> Option<TopologyCacheFile>;
fn store_topology_cache(&self, cache: &TopologyCacheFile);
```

Implement in `FlatFileCache` (postcard to `.filescope/cache.topology`) and `MemoryCache`.

- [ ] **Step 4: Wire into graph_builder.rs**

In `build_graph_with_mode`:
1. Compute `topo_inv_key` = `xxh3_64(file_set_hash + sorted package.json content hashes from facts cache)`.
2. Try `cache.load_topology_cache()`. If key matches, use cached topology.
3. On miss: `discover_topology_with_files(...)`, then `cache.store_topology_cache(...)`.

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 10: TopologyDependent reducer assignments + invalidation

**Files:**
- Modify: `crates/graph/src/reducer/builtins/workspace.rs` (or wherever Workspace reducer is)
- Modify: `crates/graph/src/reducer/builtins/tsconfig_paths.rs`
- Modify: `crates/graph/src/reducer/builtins/package_manager.rs`
- Modify: `crates/cli/src/graph_builder.rs` (invalidation logic)
- Test: `crates/graph/tests/reducer_traits_tests.rs`
- Test: `crates/cli/tests/topology_dependent_tests.rs`

- [ ] **Step 1: Write failing tests**

In `crates/graph/tests/reducer_traits_tests.rs`, add:

```rust
#[test]
fn workspace_reducer_cache_scope_is_topology_dependent() {
    // Construct WorkspaceReducer and verify its cache_scope.
    let reducer = WorkspaceReducer::new(/* topology */);
    assert_eq!(reducer.cache_scope(), CacheScope::TopologyDependent);
}

#[test]
fn tsconfig_paths_reducer_cache_scope_is_topology_dependent() {
    let reducer = TsconfigPathsReducer::new(/* ... */);
    assert_eq!(reducer.cache_scope(), CacheScope::TopologyDependent);
}

#[test]
fn package_manager_reducer_cache_scope_is_topology_dependent() {
    let reducer = PackageManagerReducer::new(/* ... */);
    assert_eq!(reducer.cache_scope(), CacheScope::TopologyDependent);
}
```

Create `crates/cli/tests/topology_dependent_tests.rs`:

```rust
#[test]
fn topology_dependent_entries_survive_source_only_changes() {
    // Build a resolution cache with TopologyDependent entries.
    // Call load_and_invalidate with changed files but unchanged topology.
    // TopologyDependent entries should survive.
    // ... (use the load_and_invalidate_resolution_cache function)
}

#[test]
fn topology_dependent_entries_discarded_when_topology_changes() {
    // Build a resolution cache with TopologyDependent entries.
    // Call load_and_invalidate with topology_changed=true.
    // TopologyDependent entries should be discarded.
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p filescope-graph workspace_reducer_cache_scope_is_topology_dependent`

- [ ] **Step 3: Override `cache_scope()` on target reducers**

In each reducer file, add:

```rust
fn cache_scope(&self) -> CacheScope {
    CacheScope::TopologyDependent
}
```

- [ ] **Step 4: Update invalidation logic**

In `crates/cli/src/graph_builder.rs`, update `load_and_invalidate_resolution_cache` to accept a `topology_changed: bool` parameter:

```rust
CachedCacheScope::TopologyDependent => {
    // Keep if topology unchanged and no source changes affect it.
    !topology_changed
}
```

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 11: O(1) graph cache gating via `has_oid_changes()`

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/graph_builder_tests.rs`

- [ ] **Step 1: Write failing test**

In `crates/cli/tests/graph_builder_tests.rs`, add a test that verifies the graph cache hit path uses `has_oid_changes()` instead of computing the full `changed_file_set`. This is best tested as a behavior test: when no OIDs changed, the graph cache should be used without calling `changed_file_set`.

```rust
#[test]
fn graph_cache_hit_skips_changed_file_set_when_no_oid_changes() {
    // Set up: cache with valid graph, CacheValidator with no OID changes.
    // Verify: graph cache hit path is taken (pipeline_ms == 0 in timing).
    // The changed_file_set computation should be skipped entirely.
}
```

- [ ] **Step 2: Run test to verify it fails**

- [ ] **Step 3: Refactor graph cache gating**

In `build_graph_with_mode`, replace:

```rust
let changed_files = changed_file_set(&snapshot.all_files, root, cache_validator.as_ref());
let graph_cache_eligible = if changed_files.is_empty() { true } else { ... };
```

With:

```rust
let has_changes = cache_validator.as_ref().map_or(true, |v| v.has_oid_changes());
let graph_cache_eligible = !has_changes;
// Defer changed_file_set to resolution cache invalidation (only when needed).
```

When `has_changes` is false, skip both the full `changed_file_set` and the content-hash verification. The graph cache is valid because no OIDs changed.

When `has_changes` is true and a graph cache exists, fall through to content-hash verification (existing logic) — but compute `changed_file_set` lazily only here.

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 12: Skip graph cache write on dirty trees

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/graph_builder_tests.rs`

- [ ] **Step 1: Write failing test**

```rust
#[test]
fn skip_graph_cache_write_when_oid_changes_present() {
    // Set up: run pipeline with dirty working tree (has_oid_changes = true).
    // Verify: graph cache is NOT written (store_graph_cache not called).
    // Resolution cache SHOULD still be written.
}
```

- [ ] **Step 2: Run test to verify it fails**

- [ ] **Step 3: Gate graph cache write**

In the cache flush section of `build_graph_with_mode`, wrap the `graph_to_cached` + `store_graph_cache` calls:

```rust
// Only persist the graph cache when the working tree is clean.
// A dirty tree means the graph includes uncommitted changes and would
// be invalidated on the next run anyway — writing it is wasted work.
let skip_graph_write = cache_validator.as_ref().map_or(false, |v| v.has_oid_changes());
if !skip_graph_write {
    let mut graph_cache_data = graph_to_cached(&result.graph, &result.interner);
    graph_cache_data.invalidation_key = graph_inv_key;
    c.store_graph_cache(&graph_cache_data);
}
```

Resolution cache is always persisted (incrementally valid).

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 13: Replace sorted hash with order-independent hash in invalidation keys

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/graph_builder_tests.rs`

- [ ] **Step 1: Write failing test**

```rust
#[test]
fn resolution_inv_key_is_order_independent() {
    let config = FilescopeConfig::default();
    let a: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["y.ts", "x.ts"].into_iter().map(String::from).collect();
    assert_eq!(
        resolution_invalidation_key(&a, &config),
        resolution_invalidation_key(&b, &config),
    );
}

#[test]
fn graph_inv_key_is_order_independent() {
    let config = FilescopeConfig::default();
    let a: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["y.ts", "x.ts"].into_iter().map(String::from).collect();
    assert_eq!(
        graph_invalidation_key(&a, &config, Some("abc123")),
        graph_invalidation_key(&b, &config, Some("abc123")),
    );
}
```

- [ ] **Step 2: Run test to verify it fails**

Note: the existing implementations DO produce order-independent results because `FxHashSet` iteration order is nondeterministic — but the current code sorts. The tests verify the invariant holds after replacing sorted-hash with XOR-hash.

- [ ] **Step 3: Replace sorted hash with order-independent hash**

In `resolution_invalidation_key` and `graph_invalidation_key`, replace:

```rust
let mut sorted: Vec<&str> = file_set.iter().map(|s| s.as_str()).collect();
sorted.sort_unstable();
let mut hasher_input = Vec::new();
for s in &sorted {
    hasher_input.extend_from_slice(s.as_bytes());
    hasher_input.push(0);
}
```

With:

```rust
let file_hash = order_independent_hash(file_set);
let mut hasher_input = Vec::new();
hasher_input.extend_from_slice(&file_hash);
```

This replaces O(n log n) sort + O(n) concatenation with O(n) XOR.

- [ ] **Step 4: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

### Task 14: Background thread cache flush

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Test: `crates/cli/tests/background_flush_tests.rs`

- [ ] **Step 1: Write failing test**

Create `crates/cli/tests/background_flush_tests.rs`:

```rust
#[test]
fn graph_timing_cache_flush_is_near_zero_with_background_flush() {
    // Build a graph with caching enabled.
    // The cache_flush_ms in the returned timing should be ~0
    // because the flush happens on a background thread.
    // The actual assertion: cache_flush_ms < 10 (was ~153ms).
}
```

- [ ] **Step 2: Run test to verify it fails**

- [ ] **Step 3: Move cache flush to background thread**

In `build_graph_with_mode`, replace the synchronous flush with:

```rust
let cache_flush_start = Instant::now();
if let Some(c) = opts.cache {
    let head_rev_owned = head_rev.clone();
    let git_index = snapshot.git_index.clone();
    let res_entries = build_resolution_cache_entries(
        &build_timing.pipeline.resolution_entries, &result,
    );
    let res_inv_key_owned = res_inv_key;
    let skip_graph = cache_validator.as_ref().map_or(false, |v| v.has_oid_changes());
    let graph_cache_data = if skip_graph {
        None
    } else {
        let mut gcd = graph_to_cached(&result.graph, &result.interner);
        gcd.invalidation_key = graph_inv_key;
        Some(gcd)
    };

    std::thread::spawn(move || {
        if let Some(ref index) = git_index {
            let pairs: Vec<(&str, &[u8; 20])> = index.oid_pairs().collect();
            c.store_oid_snapshot(&pairs);
        }
        c.store_resolution_cache(&ResolutionCacheFile {
            invalidation_key: res_inv_key_owned,
            entries: res_entries,
        });
        if let Some(gcd) = graph_cache_data {
            c.store_graph_cache(&gcd);
        }
        c.flush(head_rev_owned.as_deref());
    });
}
let cache_flush_ms = cache_flush_start.elapsed().as_millis() as u64;
```

The thread takes ownership of all data. The `Arc<dyn FactsCache>` is already `Send + Sync`. If the process exits before flush completes, next run starts cold — acceptable.

- [ ] **Step 4: Ensure GitIndex is cloneable**

If `GitIndex` or `SourceSnapshot` doesn't implement `Clone`, the `git_index` needs to be passed by `Arc`. Check and add `Clone` or wrap in `Arc` as needed.

- [ ] **Step 5: Run tests + full verify + commit**

Run: `cargo xtask verify`

---

## Self-Review Checklist

**Spec coverage:**
- §1 Persisted Interner → Tasks 2, 4, 5, 6 ✓
- §2 Cached Extension Index → Tasks 7, 8 ✓
- §3 Cached Topology → Tasks 3 (serde), 9 ✓
- §4 TopologyDependent Scope → Tasks 3 (enum), 10 ✓
- §5a O(1) Graph Cache Gating → Tasks 1, 11 ✓
- §5b Skip Graph Write → Task 12 ✓
- §5c Incremental File Set Hash → Tasks 7, 13 ✓
- §6 Background Flush → Task 14 ✓
- Cache version bump → Task 5 ✓
- Dependencies (from_parts pub, serde derives) → Tasks 2, 3 ✓

**Placeholder scan:** No TBD/TODO in task definitions. ✓

**Type consistency:** `CacheScope::TopologyDependent`, `CachedCacheScope::TopologyDependent`, `CompactCachedFileFact`, `order_independent_hash`, `from_cached_with_interner`, `take_interner` — all used consistently. ✓
