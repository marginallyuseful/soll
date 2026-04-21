//! Tests for MiniflareWorkerRefReducer — verifies Miniflare test file graph
//! reduction.
//!
//! The reducer reads `"miniflare_worker_refs"` annotations from the facts map,
//! resolves wrangler config paths relative to test files, reads
//! `"wrangler_config"` annotations from the config files, and creates edges:
//! test file -> config file -> entry point. Tests use synthetic data
//! (pre-built FactsMap + ImportGraph) rather than running the full pipeline.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::miniflare_worker_ref::MiniflareWorkerRef;
use soll_facts::custom::wrangler_config::WranglerConfig;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::miniflare_worker_ref::MiniflareWorkerRefReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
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

/// Build a minimal FileFact with miniflare_worker_refs annotation.
fn make_miniflare_test_fact(
    path: &str,
    interner: &mut Interner,
    refs: &[MiniflareWorkerRef],
) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    let refs_vec = refs.to_vec();
    annotations.set("miniflare_worker_refs", &refs_vec);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::TypeScript,
        ),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: empty_parsed_file(file_id),
        annotations,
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

/// Helper to add a FileNode to the graph for a given path.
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

/// Helper to run the MiniflareWorkerRefReducer over a prepared FactsMap + ImportGraph.
/// Returns the DiagnosticBag for assertion.
fn run_reducer(
    facts: &FactsMap,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    fs: &MemoryFs,
    topology: &WorkspaceTopology,
) -> DiagnosticBag {
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let root = Path::new("/p");
    let reducer = MiniflareWorkerRefReducer::new();
    let mut ctx = ReducerContext {
        graph,
        facts,
        interner,
        vfs: fs,
        root,
        diagnostics: &mut diag,
        topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.reduce(&mut ctx);
    diag
}

// ─── Test 1: Single worker ref creates edges ────────────────────────────────

#[test]
fn single_worker_ref_creates_edges() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Test file at packages/api/test/worker.test.ts with ref to ../wrangler.toml
    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("my-worker".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/api/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Wrangler config at packages/api/wrangler.toml with main: src/index.ts
    let config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact =
        make_wrangler_config_fact("packages/api/wrangler.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/worker.test.ts",
        &mut interner,
    );
    add_node(&mut graph, "packages/api/wrangler.toml", &mut interner);
    let entry_id = add_node(&mut graph, "packages/api/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> config edge
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports
        .iter()
        .any(|e| e.to == config_id && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_config_edge,
        "test file should have a resolved edge to wrangler config"
    );

    // config -> entry point edge
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_entry_edge = config_imports
        .iter()
        .any(|e| e.to == entry_id && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_entry_edge,
        "config file should have a resolved edge to entry point"
    );

    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 2: Multiple worker refs in same file ─────────────────────────────

#[test]
fn multiple_worker_refs_create_edges_for_each() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![
        MiniflareWorkerRef {
            wrangler_config_path: Some("../wrangler.toml".to_owned()),
            name: Some("worker-a".to_owned()),
        },
        MiniflareWorkerRef {
            wrangler_config_path: Some("../../../services/auth/wrangler.toml".to_owned()),
            name: Some("worker-b".to_owned()),
        },
    ];
    let test_fact = make_miniflare_test_fact(
        "packages/api/test/integration.test.ts",
        &mut interner,
        &refs,
    );
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // First wrangler config
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/api/wrangler.toml", &mut interner, &config_a);
    let config_a_id = config_a_fact.file_id;
    facts.insert(config_a_fact);

    // Second wrangler config
    let config_b = WranglerConfig {
        main: Some("src/main.ts".to_owned()),
        name: Some("worker-b".to_owned()),
        services: vec![],
    };
    let config_b_fact =
        make_wrangler_config_fact("services/auth/wrangler.toml", &mut interner, &config_b);
    let config_b_id = config_b_fact.file_id;
    facts.insert(config_b_fact);

    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/integration.test.ts",
        &mut interner,
    );
    add_node(&mut graph, "packages/api/wrangler.toml", &mut interner);
    let entry_a_id = add_node(&mut graph, "packages/api/src/index.ts", &mut interner);
    add_node(&mut graph, "services/auth/wrangler.toml", &mut interner);
    let entry_b_id = add_node(&mut graph, "services/auth/src/main.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> config_a edge
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_a_id),
        "test should have edge to first config"
    );
    assert!(
        test_imports.iter().any(|e| e.to == config_b_id),
        "test should have edge to second config"
    );

    // config_a -> entry_a edge
    let config_a_imports: Vec<_> = graph.imports(config_a_id).collect();
    assert!(
        config_a_imports.iter().any(|e| e.to == entry_a_id),
        "first config should have edge to its entry point"
    );

    // config_b -> entry_b edge
    let config_b_imports: Vec<_> = graph.imports(config_b_id).collect();
    assert!(
        config_b_imports.iter().any(|e| e.to == entry_b_id),
        "second config should have edge to its entry point"
    );

    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 3: Missing config file emits WranglerConfigMissing ────────────────

#[test]
fn missing_config_file_emits_diagnostic() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("my-worker".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/api/test/worker.test.ts", &mut interner, &refs);
    facts.insert(test_fact);

    // No wrangler config fact and no node in graph for the config file
    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/worker.test.ts",
        &mut interner,
    );

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    assert_eq!(diag.len(), 1, "should emit exactly one diagnostic");
    assert_eq!(
        diag.diagnostics().first().unwrap().code,
        ErrorCode::WranglerConfigMissing,
        "diagnostic should be WranglerConfigMissing"
    );
}

// ─── Test 4: Missing entry point emits WranglerEntryUnresolved ──────────────

#[test]
fn missing_entry_point_emits_diagnostic() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("my-worker".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/api/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let config = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact =
        make_wrangler_config_fact("packages/api/wrangler.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/worker.test.ts",
        &mut interner,
    );
    add_node(&mut graph, "packages/api/wrangler.toml", &mut interner);
    // Note: packages/api/src/index.ts is NOT in the graph

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> config edge should still exist
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_id),
        "test should still have edge to config even when entry point is missing"
    );

    assert_eq!(diag.len(), 1, "should emit exactly one diagnostic");
    assert_eq!(
        diag.diagnostics().first().unwrap().code,
        ErrorCode::WranglerEntryUnresolved,
        "diagnostic should be WranglerEntryUnresolved"
    );
}

// ─── Test 5: wrangler_config_path is None → skipped ────────────────────────

#[test]
fn none_config_path_is_skipped() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: None,
        name: Some("my-worker".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/api/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/worker.test.ts",
        &mut interner,
    );

    let edge_count_before = graph.edge_count();

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    assert_eq!(
        graph.edge_count(),
        edge_count_before,
        "no edges should be added when wrangler_config_path is None"
    );
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.is_empty(),
        "test file should have no import edges"
    );
    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 6: No miniflare_worker_refs annotations → no-op ──────────────────

#[test]
fn no_miniflare_annotations_is_noop() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let fact = make_source_fact("src/app.ts", &mut interner);
    let file_id = fact.file_id;
    facts.insert(fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new("src/app.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let edge_count_before = graph.edge_count();

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    assert_eq!(
        graph.edge_count(),
        edge_count_before,
        "no edges should be added when no miniflare_worker_refs annotations exist"
    );
    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 7: Config exists but has no main field → no entry point edge ──────

#[test]
fn config_without_main_creates_no_entry_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("my-worker".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/api/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Config with no main field
    let config = WranglerConfig {
        main: None,
        name: Some("my-worker".to_owned()),
        services: vec![],
    };
    let config_fact =
        make_wrangler_config_fact("packages/api/wrangler.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    add_node(
        &mut graph,
        "packages/api/test/worker.test.ts",
        &mut interner,
    );
    add_node(&mut graph, "packages/api/wrangler.toml", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> config edge should exist
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_id),
        "test should still have edge to config when config has no main"
    );

    // config should have NO outgoing edges (no entry point)
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    assert!(
        config_imports.is_empty(),
        "config without main should have no outgoing edges"
    );

    // No diagnostics from the reducer (WranglerMainMissing was already emitted
    // by the collector)
    assert!(
        diag.is_empty(),
        "no diagnostics — WranglerMainMissing is emitted by collector, not reducer"
    );
}

// ─── Test 8: Reducer name is "MiniflareWorkerRef" ───────────────────────────

#[test]
fn reducer_name() {
    let reducer = MiniflareWorkerRefReducer::new();
    assert_eq!(reducer.name(), "MiniflareWorkerRef");
}

// ─── Test 9: Service binding creates edges to bound worker ─────────────────

#[test]
fn service_binding_creates_edges_to_bound_worker() {
    use soll_facts::custom::wrangler_config::ServiceBinding;

    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Test file referencing worker A's config
    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("worker-a".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/a/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Worker A config with service binding to worker B
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![ServiceBinding {
            binding: "B".to_owned(),
            service: "worker-b".to_owned(),
        }],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/a/wrangler.toml", &mut interner, &config_a);
    let config_a_id = config_a_fact.file_id;
    facts.insert(config_a_fact);

    // Worker B config (target of service binding)
    let config_b = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-b".to_owned()),
        services: vec![],
    };
    let config_b_fact =
        make_wrangler_config_fact("packages/b/wrangler.toml", &mut interner, &config_b);
    let config_b_id = config_b_fact.file_id;
    facts.insert(config_b_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "packages/a/test/worker.test.ts", &mut interner);
    add_node(&mut graph, "packages/a/wrangler.toml", &mut interner);
    let entry_a_id = add_node(&mut graph, "packages/a/src/index.ts", &mut interner);
    add_node(&mut graph, "packages/b/wrangler.toml", &mut interner);
    let entry_b_id = add_node(&mut graph, "packages/b/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> config_a edge (direct)
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_a_id),
        "test should have edge to worker A config"
    );

    // config_a -> entry_a edge (direct)
    let config_a_imports: Vec<_> = graph.imports(config_a_id).collect();
    assert!(
        config_a_imports.iter().any(|e| e.to == entry_a_id),
        "config A should have edge to its entry point"
    );

    // test -> config_b edge (via service binding)
    assert!(
        test_imports.iter().any(|e| e.to == config_b_id),
        "test should have edge to worker B config via service binding"
    );

    // config_b -> entry_b edge (via service binding)
    let config_b_imports: Vec<_> = graph.imports(config_b_id).collect();
    assert!(
        config_b_imports.iter().any(|e| e.to == entry_b_id),
        "config B should have edge to its entry point via service binding"
    );

    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 10: Transitive service binding A → B → C ─────────────────────────

#[test]
fn transitive_service_binding_a_b_c() {
    use soll_facts::custom::wrangler_config::ServiceBinding;

    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Test file referencing worker A's config
    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("worker-a".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/a/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Worker A -> B
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![ServiceBinding {
            binding: "B".to_owned(),
            service: "worker-b".to_owned(),
        }],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/a/wrangler.toml", &mut interner, &config_a);
    facts.insert(config_a_fact);

    // Worker B -> C
    let config_b = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-b".to_owned()),
        services: vec![ServiceBinding {
            binding: "C".to_owned(),
            service: "worker-c".to_owned(),
        }],
    };
    let config_b_fact =
        make_wrangler_config_fact("packages/b/wrangler.toml", &mut interner, &config_b);
    let config_b_id = config_b_fact.file_id;
    facts.insert(config_b_fact);

    // Worker C (leaf)
    let config_c = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-c".to_owned()),
        services: vec![],
    };
    let config_c_fact =
        make_wrangler_config_fact("packages/c/wrangler.toml", &mut interner, &config_c);
    let config_c_id = config_c_fact.file_id;
    facts.insert(config_c_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "packages/a/test/worker.test.ts", &mut interner);
    add_node(&mut graph, "packages/a/wrangler.toml", &mut interner);
    add_node(&mut graph, "packages/a/src/index.ts", &mut interner);
    add_node(&mut graph, "packages/b/wrangler.toml", &mut interner);
    let entry_b_id = add_node(&mut graph, "packages/b/src/index.ts", &mut interner);
    add_node(&mut graph, "packages/c/wrangler.toml", &mut interner);
    let entry_c_id = add_node(&mut graph, "packages/c/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test should have edges to all three configs (A directly, B and C transitively)
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_b_id),
        "test should have edge to worker B config (transitive via A)"
    );
    assert!(
        test_imports.iter().any(|e| e.to == config_c_id),
        "test should have edge to worker C config (transitive via A→B)"
    );

    // config_b -> entry_b
    let config_b_imports: Vec<_> = graph.imports(config_b_id).collect();
    assert!(
        config_b_imports.iter().any(|e| e.to == entry_b_id),
        "config B should have edge to its entry point"
    );

    // config_c -> entry_c
    let config_c_imports: Vec<_> = graph.imports(config_c_id).collect();
    assert!(
        config_c_imports.iter().any(|e| e.to == entry_c_id),
        "config C should have edge to its entry point"
    );

    assert!(diag.is_empty(), "no diagnostics should be emitted");
}

// ─── Test 11: Service target not found emits diagnostic ─────────────────────

#[test]
fn service_target_not_found_emits_diagnostic() {
    use soll_facts::custom::wrangler_config::ServiceBinding;

    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("worker-a".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/a/test/worker.test.ts", &mut interner, &refs);
    facts.insert(test_fact);

    // Worker A references a non-existent worker
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![ServiceBinding {
            binding: "GHOST".to_owned(),
            service: "ghost-worker".to_owned(),
        }],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/a/wrangler.toml", &mut interner, &config_a);
    facts.insert(config_a_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "packages/a/test/worker.test.ts", &mut interner);
    add_node(&mut graph, "packages/a/wrangler.toml", &mut interner);
    add_node(&mut graph, "packages/a/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let service_diags: Vec<_> = diag
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::WranglerServiceTargetMissing)
        .collect();
    assert_eq!(
        service_diags.len(),
        1,
        "should emit exactly one WranglerServiceTargetMissing diagnostic"
    );
    assert!(
        service_diags[0].message.contains("ghost-worker"),
        "diagnostic message should mention the missing worker name"
    );
}

// ─── Test 12: Service binding cycle detected ────────────────────────────────

#[test]
fn service_binding_cycle_detected() {
    use soll_facts::custom::wrangler_config::ServiceBinding;

    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("worker-a".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/a/test/worker.test.ts", &mut interner, &refs);
    facts.insert(test_fact);

    // Worker A -> B
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![ServiceBinding {
            binding: "B".to_owned(),
            service: "worker-b".to_owned(),
        }],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/a/wrangler.toml", &mut interner, &config_a);
    facts.insert(config_a_fact);

    // Worker B -> A (cycle!)
    let config_b = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-b".to_owned()),
        services: vec![ServiceBinding {
            binding: "A".to_owned(),
            service: "worker-a".to_owned(),
        }],
    };
    let config_b_fact =
        make_wrangler_config_fact("packages/b/wrangler.toml", &mut interner, &config_b);
    facts.insert(config_b_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "packages/a/test/worker.test.ts", &mut interner);
    add_node(&mut graph, "packages/a/wrangler.toml", &mut interner);
    add_node(&mut graph, "packages/a/src/index.ts", &mut interner);
    add_node(&mut graph, "packages/b/wrangler.toml", &mut interner);
    add_node(&mut graph, "packages/b/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let cycle_diags: Vec<_> = diag
        .diagnostics()
        .iter()
        .filter(|d| d.code == ErrorCode::WranglerServiceCycle)
        .collect();
    assert!(
        !cycle_diags.is_empty(),
        "should emit WranglerServiceCycle diagnostic for A→B→A cycle"
    );
}

// ─── Test 13: Empty services array produces no additional edges ─────────────

#[test]
fn empty_services_array_no_additional_edges() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let refs = vec![MiniflareWorkerRef {
        wrangler_config_path: Some("../wrangler.toml".to_owned()),
        name: Some("worker-a".to_owned()),
    }];
    let test_fact =
        make_miniflare_test_fact("packages/a/test/worker.test.ts", &mut interner, &refs);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Worker A with empty services
    let config_a = WranglerConfig {
        main: Some("src/index.ts".to_owned()),
        name: Some("worker-a".to_owned()),
        services: vec![],
    };
    let config_a_fact =
        make_wrangler_config_fact("packages/a/wrangler.toml", &mut interner, &config_a);
    let config_a_id = config_a_fact.file_id;
    facts.insert(config_a_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "packages/a/test/worker.test.ts", &mut interner);
    add_node(&mut graph, "packages/a/wrangler.toml", &mut interner);
    let entry_a_id = add_node(&mut graph, "packages/a/src/index.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let diag = run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // Should only have direct edges: test -> config, config -> entry
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert_eq!(
        test_imports.len(),
        1,
        "test should have exactly one edge (to config)"
    );
    assert!(
        test_imports.iter().any(|e| e.to == config_a_id),
        "test should have edge to config"
    );

    let config_imports: Vec<_> = graph.imports(config_a_id).collect();
    assert_eq!(
        config_imports.len(),
        1,
        "config should have exactly one edge (to entry point)"
    );
    assert!(
        config_imports.iter().any(|e| e.to == entry_a_id),
        "config should have edge to entry point"
    );

    assert!(diag.is_empty(), "no diagnostics should be emitted");
}
