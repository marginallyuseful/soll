//! Integration tests for batch fact collection.
//!
//! Verifies that `collect_facts` correctly aggregates per-file extraction
//! results, skips non-TS files without emitting diagnostics, and records
//! a diagnostic (while still returning other facts) when a file cannot be read.
//!
//! All tests use `MemoryFs` to avoid disk I/O.

use std::path::{Path, PathBuf};

use filescope_core::{DiagnosticBag, Interner, MemoryFs};
use filescope_facts::collection::{collect_facts, CollectFactsContext};
use filescope_facts::custom::registry::FactCollectorRegistry;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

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
    };
    let (map, _profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 1, "valid file must still produce a fact");
    assert_eq!(diagnostics.len(), 1, "one diagnostic for the missing file");
}

#[test]
fn collect_facts_oversized_file_excluded_from_map_and_timing() {
    // Files exceeding MAX_PARSE_SIZE (50 KiB) should not appear in the
    // FactsMap and should not be counted in the parse timing profile.
    let big_content = "x".repeat(101 * 1024);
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
    };
    let (map, profile, _sub_timing) =
        collect_facts(&files, &mut interner, &mut diagnostics, &ctx, None);

    assert_eq!(map.len(), 1, "only the small file should be in the map");
    assert_eq!(
        profile.file_count, 1,
        "oversized file must not appear in timing profile"
    );
    // The diagnostic for the oversized file should still be present.
    assert!(
        diagnostics
            .diagnostics()
            .iter()
            .any(|d| d.code == filescope_core::ErrorCode::OversizedFile),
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
fn oversized_file_skipped_via_index_sizes() {
    // When index_sizes reports a file as larger than MAX_PARSE_SIZE, the file
    // must be skipped without going through the stat syscall path.
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    fs.add_file("/project/src/big.ts", "export const x = 1;");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let mut index_sizes = rustc_hash::FxHashMap::default();
    index_sizes.insert("src/big.ts".to_owned(), 200 * 1024);

    let ctx = CollectFactsContext {
        root,
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: Some(&index_sizes),
        blob_cache: None,
        resolved_manifest: None,
    };

    let (map, _profile, _timing) = collect_facts(
        &[root.join("src/big.ts")],
        &mut interner,
        &mut diagnostics,
        &ctx,
        None,
    );

    assert!(
        map.is_empty(),
        "oversized file should be skipped via index_sizes"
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
