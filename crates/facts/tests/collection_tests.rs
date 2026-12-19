//! Integration tests for batch fact collection.
//!
//! Verifies that `collect_facts` correctly aggregates per-file extraction
//! results, skips non-TS files without emitting diagnostics, and records
//! a diagnostic (while still returning other facts) when a file cannot be read.
//!
//! All tests use `MemoryFs` to avoid disk I/O.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use soll_core::{DiagnosticBag, Interner, MemoryFs};
use soll_facts::collection::{collect_facts, effective_fingerprint, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Smallest size in bytes at which a JavaScript or TypeScript file is no longer parsed.
const OVERSIZED_TYPESCRIPT_BYTES: usize = 2 * 1024 * 1024 + 1;

/// Builds a `MemoryFs` pre-loaded with all provided `(path, content)` pairs.
fn make_fs(entries: &[(&str, &str)]) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (path, content) in entries {
        fs.add_file(path, content);
    }
    fs
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn collect_facts_empty_list_returns_empty_map() {
    // Passing an empty file set must produce an empty FactsMap with zero
    // diagnostics — no extraction logic should run at all.
    let fs = MemoryFs::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let root = Path::new("/project");
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&[], &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 0, "empty input must yield empty map");
    assert!(diagnostics.is_empty(), "no diagnostics for empty input");
}

#[test]
fn collect_facts_two_ts_files_returns_map_with_len_two() {
    // The happy-path case: two distinct TypeScript source files both land in
    // the FactsMap with no diagnostics.
    let fs = make_fs(&[
        ("/project/src/a.ts", "export const a = 1;"),
        ("/project/src/b.ts", "export const b = 2;"),
    ]);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let root = Path::new("/project");
    let files = vec![
        PathBuf::from("/project/src/a.ts"),
        PathBuf::from("/project/src/b.ts"),
    ];
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 2, "expected two facts for two TS files");
    assert!(diagnostics.is_empty(), "no diagnostics for valid TS files");
}

#[test]
fn collect_facts_skips_json_files_without_diagnostic() {
    // Non-TS files (JSON, TOML, …) should be skipped silently: no entry in the
    // map, no diagnostic, because callers may pass any paths from a directory
    // walk and it is not an error to include non-source files.
    let fs = make_fs(&[("/project/package.json", r#"{"name":"test"}"#)]);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let root = Path::new("/project");
    let files = vec![PathBuf::from("/project/package.json")];
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 0, "JSON file must not produce a fact");
    assert!(
        diagnostics.is_empty(),
        "skipping non-TS files must be silent"
    );
}

#[test]
fn collect_facts_nonexistent_file_adds_diagnostic_and_returns_other_facts() {
    // When one file in a batch cannot be read the function must:
    //  1. Emit exactly one diagnostic for the missing file.
    //  2. Still return facts for any other valid files in the batch.
    let fs = make_fs(&[("/project/src/ok.ts", "export const x = 1;")]);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let root = Path::new("/project");
    let files = vec![
        PathBuf::from("/project/src/ok.ts"),
        PathBuf::from("/project/src/missing.ts"), // not in MemoryFs
    ];
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 1, "valid file must still produce a fact");
    assert_eq!(diagnostics.len(), 1, "one diagnostic for the missing file");
}

#[test]
fn collect_facts_oversized_file_included_with_hash_and_diagnostic() {
    // Files exceeding MAX_PARSE_SIZE are included as leaf nodes with a content
    // hash for change detection but without parsed imports or exports.
    let big_content = "x".repeat(OVERSIZED_TYPESCRIPT_BYTES);
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/small.ts", "export const x = 1;");
    fs.add_file("/project/dist/bundle.js", &big_content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let root = Path::new("/project");
    let files = vec![
        PathBuf::from("/project/src/small.ts"),
        PathBuf::from("/project/dist/bundle.js"),
    ];
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    // Both files should appear in the map — the oversized file is included as
    // a leaf node with a content hash for change detection.
    assert_eq!(
        map.len(),
        2,
        "both the small and oversized file should be in the map"
    );
    // The diagnostic for the oversized file should still be present.
    assert!(
        diagnostics
            .diagnostics()
            .iter()
            .any(|d| d.code == soll_core::ErrorCode::OversizedFile),
        "expected OversizedFile diagnostic"
    );
}

// Note: outlier suppression (stddev gate) is tested via unit tests in
// collection.rs::tests::build_timing_profile_* which don't suffer from
// rayon scheduling jitter.

#[test]
fn chunked_dispatch_produces_same_results() {
    // Verifies that switching from par_iter to par_chunks does not change the
    // behavioral contract of collect_facts: all 15 files across three directories
    // must be extracted and counted, regardless of which rayon chunk they fall in.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    for dir in &["src/a", "src/b", "src/c"] {
        for i in 0..5 {
            fs.add_file(
                &format!("/project/{dir}/file{i}.ts"),
                &format!("import './file{}';\nexport const x{i} = 1;", (i + 1) % 5),
            );
        }
    }

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let files: Vec<_> = ["src/a", "src/b", "src/c"]
        .iter()
        .flat_map(|dir| (0..5).map(move |i| root.join(format!("{dir}/file{i}.ts"))))
        .collect();

    let (map, profile, _) = collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 15);
    assert_eq!(profile.file_count, 15);
}

#[test]
fn oversized_file_included_via_index_sizes() {
    // When index_sizes reports a file as larger than MAX_PARSE_SIZE, the file
    // is no longer short-circuited. Instead it falls through to the normal
    // extraction path, which reads the file, computes a content hash, and
    // returns a minimal FileFact with empty imports for change detection.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    // Note: the actual file content is small (the index size entry is what
    // matters for the classification). extract_file_fact will stat the real
    // file via vfs.file_size() and use that to decide the code path.
    let big_content = "x".repeat(OVERSIZED_TYPESCRIPT_BYTES);
    fs.add_file("/project/src/big.ts", &big_content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let mut index_sizes = rustc_hash::FxHashMap::default();
    index_sizes.insert("src/big.ts".to_owned(), OVERSIZED_TYPESCRIPT_BYTES as u32);

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: Some(&index_sizes),
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let (map, _profile, _timing) = collect_facts(
        &[root.join("src/big.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
        None,
    );

    // Oversized files are now included as leaf nodes with a content hash.
    assert_eq!(
        map.len(),
        1,
        "oversized file must be included as a leaf node for change detection"
    );
    assert!(
        diagnostics
            .diagnostics()
            .iter()
            .any(|d| d.code == soll_core::ErrorCode::OversizedFile),
        "expected OversizedFile diagnostic for the included-without-parsing file"
    );
}

#[test]
fn normal_file_not_skipped_via_index_sizes() {
    // When index_sizes reports a file as small, it should be extracted normally.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add_file("/project/src/small.ts", "export const x = 1;");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let mut index_sizes = rustc_hash::FxHashMap::default();
    index_sizes.insert("src/small.ts".to_owned(), 100); // small

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: Some(&index_sizes),
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let (map, _profile, _timing) = collect_facts(
        &[root.join("src/small.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
        None,
    );

    assert_eq!(map.len(), 1, "small file should NOT be skipped");
}

#[test]
fn collect_facts_concurrent_interner_multi_file() {
    // Verifies that the concurrent interner path correctly remaps InternIds
    // across multiple files parsed in parallel, producing consistent specifiers
    // and file paths in the shared interner.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add_file(
        "/project/src/a.ts",
        "import { x } from './b';\nexport const y = 1;",
    );
    fs.add_file("/project/src/b.ts", "export const x = 2;");
    fs.add_file(
        "/project/src/c.ts",
        "import { y } from './a';\nexport default function() {}",
    );

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };

    let (map, profile, _timing) = collect_facts(
        &[
            root.join("src/a.ts"),
            root.join("src/b.ts"),
            root.join("src/c.ts"),
        ],
        &mut interner,
        &mut diagnostics,
        &ctx,
        None,
    );

    assert_eq!(map.len(), 3);
    assert_eq!(profile.file_count, 3);
    // Verify cross-file specifier resolution: "./b" and "./a" should be interned
    assert!(
        interner.lookup("./b").is_some(),
        "specifier './b' should be interned"
    );
    assert!(
        interner.lookup("./a").is_some(),
        "specifier './a' should be interned"
    );
    // Verify file paths are interned
    assert!(interner.lookup("src/a.ts").is_some());
    assert!(interner.lookup("src/b.ts").is_some());
    assert!(interner.lookup("src/c.ts").is_some());
}

// ---------------------------------------------------------------------------
// Source hash cache invalidation
// ---------------------------------------------------------------------------

/// In-memory blob cache for testing cache invalidation behavior.
struct MockBlobCache {
    blobs: Mutex<Vec<CachedFileFact>>,
}

impl MockBlobCache {
    fn new() -> Self {
        Self {
            blobs: Mutex::new(Vec::new()),
        }
    }

    fn insert(&self, fact: CachedFileFact) {
        self.blobs.lock().unwrap().push(fact);
    }
}

impl BlobCache for MockBlobCache {
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.blobs
            .lock()
            .unwrap()
            .iter()
            .find(|f| &f.content_hash == content_hash)
            .cloned()
    }

    fn put(&self, fact: &CachedFileFact) {
        self.blobs.lock().unwrap().push(fact.clone());
    }

    fn flush(&self) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn source_hash_change_invalidates_blob_cache() {
    // A blob cached with a collector-only fingerprint must NOT be served when
    // the source hash changes (e.g., soll was rebuilt with a parser fix).
    //
    // This is the regression test for the bug where parser fixes had no effect
    // because the facts cache only checked the collector fingerprint, not the
    // soll source hash.
    let fs = make_fs(&[("/project/src/index.ts", "export { x } from './a';")]);
    let root = Path::new("/project");
    let registry = FactCollectorRegistry::new();
    let old_fp = registry.fingerprint();

    // Simulate a cached blob written by the OLD binary (no source hash).
    let blob_cache = MockBlobCache::new();
    let content_hash = xxhash_rust::xxh3::xxh3_64(b"export { x } from './a';").to_le_bytes();
    blob_cache.insert(CachedFileFact {
        path: "src/index.ts".to_owned(),
        content_hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![], // intentionally wrong — stale parse result
        exports: vec![], // intentionally wrong — stale parse result
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: old_fp, // matches current collector-only fingerprint
    });

    // Create a manifest that makes the blob eligible for tier-2 lookup.
    let manifest = soll_store::types::ResolvedManifest {
        commit: [0u8; 20],
        entries: vec![("src/index.ts".to_owned(), content_hash)],
        collector_fingerprint: old_fp,
        config_hash: 0,
        changed_since: None,
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };

    // Run collect_facts with a NEW source hash (simulating soll rebuild).
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: Some(&blob_cache),
        resolved_manifest: Some(&manifest),
        source_hash: Some("new_binary_hash_abc123"),
    };

    let (map, _, timing) = collect_facts(
        &[root.join("src/index.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
        None,
    );

    // The stale cached blob had empty imports/exports. If the cache was
    // properly invalidated, collect_facts will have re-parsed the file and
    // the fact should have a non-empty export list.
    assert_eq!(map.len(), 1);
    let fact = map.iter().next().unwrap().1;
    assert!(
        !fact.parsed.exports.is_empty(),
        "expected re-parse (non-empty exports), but got empty — stale cache was served. \
         tier1_hits={}, tier2_hits={}, misses={}",
        timing.cache_tier1_hits,
        timing.cache_tier2_hits,
        timing.cache_misses,
    );
}

#[test]
fn effective_fingerprint_differs_for_different_source_hashes() {
    let base = [1u8, 2, 3, 4, 5, 6, 7, 8];
    let fp_a = effective_fingerprint(&base, Some("hash_a"));
    let fp_b = effective_fingerprint(&base, Some("hash_b"));
    let fp_none = effective_fingerprint(&base, None);

    assert_ne!(
        fp_a, fp_b,
        "different source hashes must produce different fingerprints"
    );
    assert_ne!(
        fp_a, fp_none,
        "source hash must change the fingerprint vs None"
    );
    assert_eq!(
        fp_none, base,
        "None source hash must return collector fp unchanged"
    );
}
