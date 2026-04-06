//! Tests for cache-aware `collect_facts` with the three-tier strategy.
//!
//! Verifies that `collect_facts` correctly integrates with `FactsCache`:
//!
//! - Tier 1: path-only lookup when `git_unchanged` covers the file.
//! - Tier 2: content-addressed lookup after reading + hashing.
//! - Tier 3: full extraction on cache miss, with write-back.
//! - `cache=None` path works identically to pre-cache behaviour.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use filescope_core::{DiagnosticBag, Interner, MemoryFs};
use filescope_facts::collection::{collect_facts, CollectFactsContext};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use rustc_hash::FxHashSet;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Standard project root used across all tests.
fn root() -> &'static Path {
    Path::new("/project")
}

/// Builds a `MemoryFs` pre-loaded with all provided `(path, content)` pairs.
fn make_fs(entries: &[(&str, &str)]) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (path, content) in entries {
        fs.add_file(path, content);
    }
    fs
}

/// Runs `collect_facts` with the given cache and git_unchanged set.
fn run_collect(
    files: &[PathBuf],
    fs: &MemoryFs,
    cache: Option<&Arc<dyn FactsCache>>,
    git_unchanged: Option<&FxHashSet<PathBuf>>,
) -> (
    filescope_facts::types::FactsMap,
    filescope_facts::collection::CollectFactsTiming,
) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root: root(),
        vfs: fs,
        registry: &registry,
        cache,
        git_unchanged,
    };
    let (map, _profile, timing) = collect_facts(files, &mut interner, &mut diagnostics, &ctx);
    (map, timing)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn cache_collect_empty_cache_all_misses() {
    let fs = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b = 2;"),
    ]);
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let files = vec![
        PathBuf::from("/project/src/a.ts"),
        PathBuf::from("/project/src/b.ts"),
    ];

    let (map, timing) = run_collect(&files, &fs, Some(&cache), None);

    assert_eq!(map.len(), 2, "both files should produce facts");
    assert_eq!(timing.cache_tier1_hits, 0, "no tier-1 hits on empty cache");
    assert_eq!(timing.cache_tier2_hits, 0, "no tier-2 hits on empty cache");
    assert_eq!(timing.cache_misses, 2, "both files should be cache misses");
}

#[test]
fn cache_collect_second_call_git_unchanged_tier1_hits() {
    let fs = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b = 2;"),
    ]);
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let files = vec![
        PathBuf::from("/project/src/a.ts"),
        PathBuf::from("/project/src/b.ts"),
    ];

    // First call: populates the cache (all misses).
    let (map1, timing1) = run_collect(&files, &fs, Some(&cache), None);
    assert_eq!(map1.len(), 2);
    assert_eq!(timing1.cache_misses, 2);

    // Second call: all files in git_unchanged → tier 1 hits.
    let mut unchanged: FxHashSet<PathBuf> = FxHashSet::default();
    unchanged.insert(PathBuf::from("/project/src/a.ts"));
    unchanged.insert(PathBuf::from("/project/src/b.ts"));

    let (map2, timing2) = run_collect(&files, &fs, Some(&cache), Some(&unchanged));

    assert_eq!(map2.len(), 2, "both files should produce facts from cache");
    assert_eq!(
        timing2.cache_tier1_hits, 2,
        "both files should be tier-1 hits"
    );
    assert_eq!(timing2.cache_tier2_hits, 0);
    assert_eq!(timing2.cache_misses, 0);
}

#[test]
fn cache_collect_same_content_without_git_unchanged_tier2_hits() {
    let fs = make_fs(&[("/project/src/a.ts", "export const a = 1;")]);
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let files = vec![PathBuf::from("/project/src/a.ts")];

    // First call: populates the cache.
    let (_, timing1) = run_collect(&files, &fs, Some(&cache), None);
    assert_eq!(timing1.cache_misses, 1);

    // Second call: no git_unchanged set, but content is the same → tier 2 hit.
    let (map2, timing2) = run_collect(&files, &fs, Some(&cache), None);

    assert_eq!(
        map2.len(),
        1,
        "file should produce a fact from tier-2 cache"
    );
    assert_eq!(timing2.cache_tier1_hits, 0);
    assert_eq!(
        timing2.cache_tier2_hits, 1,
        "same content should yield tier-2 hit"
    );
    assert_eq!(timing2.cache_misses, 0);
}

#[test]
fn cache_collect_changed_content_causes_miss() {
    let fs1 = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b = 2;"),
    ]);
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let files = vec![
        PathBuf::from("/project/src/a.ts"),
        PathBuf::from("/project/src/b.ts"),
    ];

    // First call: populates cache.
    let (_, timing1) = run_collect(&files, &fs1, Some(&cache), None);
    assert_eq!(timing1.cache_misses, 2);

    // Second call with changed content for b.ts.
    let fs2 = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b_changed = 99;"),
    ]);

    let (map2, timing2) = run_collect(&files, &fs2, Some(&cache), None);

    assert_eq!(map2.len(), 2, "both files should produce facts");
    assert_eq!(
        timing2.cache_tier2_hits, 1,
        "a.ts content unchanged → tier-2 hit"
    );
    assert_eq!(timing2.cache_misses, 1, "b.ts content changed → cache miss");
}

#[test]
fn cache_collect_cache_none_works_identically() {
    let fs = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b = 2;"),
    ]);
    let files = vec![
        PathBuf::from("/project/src/a.ts"),
        PathBuf::from("/project/src/b.ts"),
    ];

    // Call without cache — should work just like the original behaviour.
    let (map, timing) = run_collect(&files, &fs, None, None);

    assert_eq!(
        map.len(),
        2,
        "both files should produce facts without cache"
    );
    assert_eq!(timing.cache_tier1_hits, 0);
    assert_eq!(timing.cache_tier2_hits, 0);
    assert_eq!(timing.cache_misses, 0, "no cache → no miss tracking");
}
