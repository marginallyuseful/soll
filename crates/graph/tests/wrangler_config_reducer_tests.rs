//! Tests for WranglerConfigReducer — verifies specifier resolution for
//! `cloudflare:*` import specifiers.
//!
//! The reducer resolves:
//! - `cloudflare:workers` → entry point file from nearest wrangler config's `main` field
//! - `cloudflare:test` → External { "@cloudflare/vitest-pool-workers" }
//! - Other `cloudflare:*` → External { specifier }
//! - Non-cloudflare specifiers → Skip
//!
//! Tests use synthetic FactsMap + ImportGraph (same pattern as bun_config_reducer_tests).

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::wrangler_config::WranglerConfig;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::wrangler_config::WranglerConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::types::ParsedFile;

/// Build an empty ParsedFile for testing.
fn empty_parsed_file(file_id: FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
    }
}

/// Build a minimal FileFact with a wrangler_config annotation.
fn make_wrangler_config_fact(
    path: &str,
    interner: &mut Interner,
    config: &WranglerConfig,
) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set("wrangler_config", config);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Data(soll_core::category::DataLanguage::Toml),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: empty_parsed_file(file_id),
        annotations,
    }
}

/// Build a minimal source FileFact without annotations.
fn make_source_fact(path: &str, interner: &mut Interner) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::TypeScript,
        ),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: empty_parsed_file(file_id),
        annotations: Annotations::new(),
    }
}

/// Helper to resolve a specifier through WranglerConfigReducer.
fn resolve(
    specifier: &str,
    from_file: &str,
    facts: &FactsMap,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    file_set: Option<&FxHashSet<String>>,
) -> (SpecifierResolution, DiagnosticBag) {
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let root = Path::new("/p");
    let reducer = WranglerConfigReducer;
    let mut ctx = ReducerContext {
        graph,
        facts,
        interner,
        vfs: &fs,
        root,
        diagnostics: &mut diag,
        topology: &topology,
        file_set,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    let result = reducer.resolve_specifier(specifier, Path::new(from_file), &mut ctx);
    (result, diag)
}

/// Helper to add a FileNode to the graph.
fn add_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    graph.add_node(FileNode {
        file_id,
        path: rpath,
        annotations: Annotations::new(),
    });
    file_id
}

// ─── Test 1: cloudflare:workers resolved to entry point file ────────────────

#[test]
fn cloudflare_workers_resolves_to_entry_point() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact = make_wrangler_config_fact("wrangler.toml", &mut interner, &config);
    facts.insert(config_fact);

    let _source_fact = make_source_fact("src/app.ts", &mut interner);
    facts.insert(_source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "wrangler.toml", &mut interner);
    let entry_id = add_node(&mut graph, "src/index.ts", &mut interner);
    add_node(&mut graph, "src/app.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("src/index.ts".to_owned());
    file_set.insert("src/app.ts".to_owned());
    file_set.insert("wrangler.toml".to_owned());

    let (result, diag) = resolve(
        "cloudflare:workers",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        Some(&file_set),
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved { file_id: entry_id },
        "cloudflare:workers should resolve to the entry point from wrangler.toml main"
    );
    assert!(
        diag.is_empty(),
        "no diagnostics should be emitted on successful resolution"
    );
}

// ─── Test 2: cloudflare:test resolved as external ───────────────────────────

#[test]
fn cloudflare_test_resolves_as_external() {
    let mut interner = Interner::new();
    let facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let (result, _diag) = resolve(
        "cloudflare:test",
        "src/app.test.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::External {
            package_name: "@cloudflare/vitest-pool-workers".to_owned(),
        },
        "cloudflare:test should resolve as external @cloudflare/vitest-pool-workers"
    );
}

// ─── Test 3: cloudflare:sockets resolved as external ────────────────────────

#[test]
fn cloudflare_other_resolves_as_external() {
    let mut interner = Interner::new();
    let facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let (result, _diag) = resolve(
        "cloudflare:sockets",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::External {
            package_name: "cloudflare:sockets".to_owned(),
        },
        "cloudflare:sockets should resolve as external with the full specifier"
    );
}

// ─── Test 4: Non-cloudflare specifier → Skip ────────────────────────────────

#[test]
fn non_cloudflare_specifier_skipped() {
    let mut interner = Interner::new();
    let facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let (result, _diag) = resolve(
        "react",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::Skip,
        "non-cloudflare specifiers should be skipped"
    );
}

// ─── Test 5: Missing wrangler config → WranglerConfigMissing diagnostic ─────

#[test]
fn missing_wrangler_config_emits_diagnostic() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Source file but no wrangler config in facts
    let source_fact = make_source_fact("src/app.ts", &mut interner);
    facts.insert(source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "src/app.ts", &mut interner);

    let (result, diag) = resolve(
        "cloudflare:workers",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::Unresolved,
        "should return Unresolved when no wrangler config exists"
    );
    assert_eq!(diag.len(), 1, "should emit exactly one diagnostic");
    assert_eq!(
        diag.diagnostics().first().unwrap().code,
        ErrorCode::WranglerConfigMissing,
        "diagnostic should be WranglerConfigMissing"
    );
}

// ─── Test 6: Wrangler config with no main → WranglerMainMissing diagnostic ──

#[test]
fn wrangler_config_without_main_emits_diagnostic() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = WranglerConfig {
        main: None,
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact = make_wrangler_config_fact("wrangler.toml", &mut interner, &config);
    facts.insert(config_fact);

    let source_fact = make_source_fact("src/app.ts", &mut interner);
    facts.insert(source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "wrangler.toml", &mut interner);
    add_node(&mut graph, "src/app.ts", &mut interner);

    let (result, diag) = resolve(
        "cloudflare:workers",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::Unresolved,
        "should return Unresolved when wrangler config has no main field"
    );
    assert_eq!(diag.len(), 1, "should emit exactly one diagnostic");
    assert_eq!(
        diag.diagnostics().first().unwrap().code,
        ErrorCode::WranglerMainMissing,
        "diagnostic should be WranglerMainMissing"
    );
}

// ─── Test 7: Entry point file not in graph → WranglerEntryUnresolved ────────

#[test]
fn entry_point_not_in_graph_emits_diagnostic() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact = make_wrangler_config_fact("wrangler.toml", &mut interner, &config);
    facts.insert(config_fact);

    let source_fact = make_source_fact("src/app.ts", &mut interner);
    facts.insert(source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "wrangler.toml", &mut interner);
    add_node(&mut graph, "src/app.ts", &mut interner);
    // Note: src/index.ts is NOT added to the graph or file_set

    let (result, diag) = resolve(
        "cloudflare:workers",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::Unresolved,
        "should return Unresolved when entry point file is not in the graph"
    );
    assert_eq!(diag.len(), 1, "should emit exactly one diagnostic");
    assert_eq!(
        diag.diagnostics().first().unwrap().code,
        ErrorCode::WranglerEntryUnresolved,
        "diagnostic should be WranglerEntryUnresolved"
    );
}

// ─── Test 8: Multiple wrangler configs → nearest one wins ───────────────────

#[test]
fn nearest_wrangler_config_wins() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Root-level config with entry at src/root-index.ts
    let root_config = WranglerConfig {
        main: Some("src/root-index.ts".to_owned()),
        name: Some("root-worker".to_owned()),
        services: vec![],
    };
    let root_config_fact = make_wrangler_config_fact("wrangler.toml", &mut interner, &root_config);
    facts.insert(root_config_fact);

    // Nested config with entry at packages/api/src/index.ts
    let nested_config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("api-worker".to_owned()),
        services: vec![],
    };
    let nested_config_fact =
        make_wrangler_config_fact("packages/api/wrangler.toml", &mut interner, &nested_config);
    facts.insert(nested_config_fact);

    let source_fact = make_source_fact("packages/api/src/handler.ts", &mut interner);
    facts.insert(source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "wrangler.toml", &mut interner);
    add_node(&mut graph, "packages/api/wrangler.toml", &mut interner);
    // The nested config's entry point (resolved relative to config dir)
    let nested_entry_id = add_node(&mut graph, "packages/api/src/index.ts", &mut interner);
    add_node(&mut graph, "src/root-index.ts", &mut interner);
    add_node(&mut graph, "packages/api/src/handler.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("packages/api/src/index.ts".to_owned());
    file_set.insert("src/root-index.ts".to_owned());
    file_set.insert("packages/api/src/handler.ts".to_owned());
    file_set.insert("wrangler.toml".to_owned());
    file_set.insert("packages/api/wrangler.toml".to_owned());

    let (result, diag) = resolve(
        "cloudflare:workers",
        "packages/api/src/handler.ts",
        &facts,
        &mut graph,
        &mut interner,
        Some(&file_set),
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved {
            file_id: nested_entry_id
        },
        "should resolve to the nearest wrangler config's entry point (packages/api/)"
    );
    assert!(
        diag.is_empty(),
        "no diagnostics should be emitted on successful resolution"
    );
}

// ─── Test 9: Reducer name is "WranglerConfig" ───────────────────────────────

#[test]
fn reducer_name() {
    let reducer = WranglerConfigReducer;
    assert_eq!(reducer.name(), "WranglerConfig");
}

// ─── Test 10: Cache scope is Global ─────────────────────────────────────────

#[test]
fn cache_scope_is_global() {
    let reducer = WranglerConfigReducer;
    assert_eq!(reducer.cache_scope(), CacheScope::Global);
}

// ─── Test 11: Relative specifiers are skipped ───────────────────────────────

#[test]
fn relative_specifiers_are_skipped() {
    let mut interner = Interner::new();
    let facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    let (result, _diag) = resolve(
        "./local-module",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        None,
    );

    assert_eq!(
        result,
        SpecifierResolution::Skip,
        "relative specifiers should be skipped"
    );
}

// ─── Test 12: Entry point resolved with extension probing via file_set ──────

#[test]
fn entry_point_resolved_with_extension_probing() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Config points to src/index (no extension)
    let config = WranglerConfig {
        main: Some("src/index".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact = make_wrangler_config_fact("wrangler.toml", &mut interner, &config);
    facts.insert(config_fact);

    let source_fact = make_source_fact("src/app.ts", &mut interner);
    facts.insert(source_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "wrangler.toml", &mut interner);
    let entry_id = add_node(&mut graph, "src/index.ts", &mut interner);
    add_node(&mut graph, "src/app.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("src/index.ts".to_owned());
    file_set.insert("src/app.ts".to_owned());
    file_set.insert("wrangler.toml".to_owned());

    let (result, diag) = resolve(
        "cloudflare:workers",
        "src/app.ts",
        &facts,
        &mut graph,
        &mut interner,
        Some(&file_set),
    );

    assert_eq!(
        result,
        SpecifierResolution::Resolved { file_id: entry_id },
        "should resolve entry point with extension probing (src/index -> src/index.ts)"
    );
    assert!(
        diag.is_empty(),
        "no diagnostics should be emitted on successful resolution"
    );
}
