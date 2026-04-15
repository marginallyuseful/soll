//! Tests for BunConfigReducer — verifies Bun config graph reduction.
//!
//! The reducer reads `"bun_config"` annotations from the facts map, resolves
//! preload scripts and env files, creates test->config edges so that a config
//! change invalidates all associated tests, and adds external package edges.
//! Tests use synthetic data (pre-built FactsMap + ImportGraph) rather than
//! running the full pipeline.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::bun_config::BunTestConfig;
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::bun_config::BunConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_parser::types::ParsedFile;

/// Build an empty ParsedFile for testing.
fn empty_parsed_file(file_id: soll_core::FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
        virtual_nodes: vec![],
    }
}

/// Build a minimal FileFact with a bun_config annotation.
fn make_bun_config_fact(path: &str, interner: &mut Interner, config: &BunTestConfig) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set("bun_config", config);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::JavaScript,
        ),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: empty_parsed_file(file_id),
        annotations,
    }
}

/// Build a minimal FileFact WITHOUT a bun_config annotation (a regular source file).
fn make_source_fact(path: &str, interner: &mut Interner) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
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

/// Helper to run the BunConfigReducer over a prepared FactsMap + ImportGraph.
fn run_reducer(
    facts: &FactsMap,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    fs: &MemoryFs,
    topology: &WorkspaceTopology,
) {
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let root = Path::new("/p");
    let reducer = BunConfigReducer::new();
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
}

/// Helper to add a FileNode to the graph for a given path.
fn add_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> soll_core::FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    graph.add_node(FileNode {
        file_id,
        path: rpath,
        annotations: Annotations::new(),
    });
    file_id
}

// ─── Test 1: No bun configs → no-op ─────────────────────────────────────────

#[test]
fn no_bun_configs_is_noop() {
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

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let edge_count_before = graph.edge_count();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    assert_eq!(
        graph.edge_count(),
        edge_count_before,
        "no-op: no edges should be added when no bun configs exist"
    );
}

// ─── Test 2: Adds "bun" package edge ─────────────────────────────────────────

#[test]
fn adds_bun_package_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let bun_importers = graph.files_importing_external("bun");
    assert!(
        bun_importers.contains(&config_id),
        "config should have an external edge to 'bun'"
    );
}

// ─── Test 3: Resolves relative preload script to file edge ───────────────────

#[test]
fn relative_preload_creates_file_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec!["./setup.ts".to_owned()],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    let setup_id = add_node(&mut graph, "setup.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // config -> setup.ts edge (Resolved)
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_setup_edge = config_imports
        .iter()
        .any(|e| e.to == setup_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_setup_edge,
        "config should have a resolved edge to relative preload script setup.ts"
    );
}

// ─── Test 4: Bare specifier preload creates external edge ────────────────────

#[test]
fn bare_specifier_preload_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec!["happy-dom".to_owned()],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let happy_dom_importers = graph.files_importing_external("happy-dom");
    assert!(
        happy_dom_importers.contains(&config_id),
        "config should have an external edge to bare specifier 'happy-dom'"
    );
}

// ─── Test 5: Assigns test files to config ────────────────────────────────────

#[test]
fn assigns_test_files_to_config() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test -> bunfig.toml edge
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports
        .iter()
        .any(|e| e.to == config_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_config_edge,
        "test file should have a resolved edge to bunfig.toml"
    );
}

// ─── Test 6: All bun test patterns matched ───────────────────────────────────

#[test]
fn all_bun_test_patterns_matched() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // All test file patterns bun recognises
    let test_paths = [
        "src/app.test.ts",
        "src/app_test.ts",
        "src/app.spec.ts",
        "src/app_spec.ts",
        "src/app.test.tsx",
        "src/app_test.tsx",
        "src/app.spec.tsx",
        "src/app_spec.tsx",
        "src/app.test.js",
        "src/app_test.js",
        "src/app.spec.js",
        "src/app_spec.js",
        "src/app.test.jsx",
        "src/app_test.jsx",
        "src/app.spec.jsx",
        "src/app_spec.jsx",
        "src/app.test.mjs",
        "src/app_test.mjs",
        "src/app.spec.mjs",
        "src/app_spec.mjs",
        "src/app.test.cjs",
        "src/app_test.cjs",
        "src/app.spec.cjs",
        "src/app_spec.cjs",
        "src/app.test.mts",
        "src/app_test.mts",
        "src/app.spec.mts",
        "src/app_spec.mts",
        "src/app.test.cts",
        "src/app_test.cts",
        "src/app.spec.cts",
        "src/app_spec.cts",
    ];

    let mut test_ids = Vec::new();
    for path in &test_paths {
        let fact = make_source_fact(path, &mut interner);
        let id = fact.file_id;
        test_ids.push((id, *path));
        facts.insert(fact);
    }

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    for (id, path) in &test_ids {
        graph.add_node(FileNode {
            file_id: *id,
            path: RootRelativePath::new(path.to_string()),
            annotations: Annotations::new(),
        });
    }

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    for (id, path) in &test_ids {
        let imports: Vec<_> = graph.imports(*id).collect();
        let has_config_edge = imports.iter().any(|e| e.to == config_id);
        assert!(
            has_config_edge,
            "test file {path} should be matched and linked to bunfig.toml"
        );
    }
}

// ─── Test 7: Source files NOT matched ────────────────────────────────────────

#[test]
fn source_files_not_matched_as_tests() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Non-test source files
    let src_paths = [
        "src/app.ts",
        "src/utils.tsx",
        "src/index.js",
        "src/helper.mjs",
        "src/config.cjs",
    ];

    let mut src_ids = Vec::new();
    for path in &src_paths {
        let fact = make_source_fact(path, &mut interner);
        let id = fact.file_id;
        src_ids.push((id, *path));
        facts.insert(fact);
    }

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    for (id, path) in &src_ids {
        graph.add_node(FileNode {
            file_id: *id,
            path: RootRelativePath::new(path.to_string()),
            annotations: Annotations::new(),
        });
    }

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    for (id, path) in &src_ids {
        let imports: Vec<_> = graph.imports(*id).collect();
        let has_config_edge = imports.iter().any(|e| e.to == config_id);
        assert!(
            !has_config_edge,
            "source file {path} should NOT be matched as a test"
        );
    }
}

// ─── Test 8: Respects root scoping ──────────────────────────────────────────

#[test]
fn respects_root_scoping() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: Some("src".to_owned()),
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Test inside root — should match
    let inside_fact = make_source_fact("src/app.test.ts", &mut interner);
    let inside_id = inside_fact.file_id;
    facts.insert(inside_fact);

    // Test outside root — should NOT match
    let outside_fact = make_source_fact("tests/e2e.test.ts", &mut interner);
    let outside_id = outside_fact.file_id;
    facts.insert(outside_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: inside_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: outside_id,
        path: RootRelativePath::new("tests/e2e.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let inside_imports: Vec<_> = graph.imports(inside_id).collect();
    let has_config_edge = inside_imports.iter().any(|e| e.to == config_id);
    assert!(
        has_config_edge,
        "test inside root 'src' should link to config"
    );

    let outside_imports: Vec<_> = graph.imports(outside_id).collect();
    let has_config_edge = outside_imports.iter().any(|e| e.to == config_id);
    assert!(
        !has_config_edge,
        "test outside root 'src' should NOT link to config"
    );
}

// ─── Test 9: Respects pathIgnorePatterns ─────────────────────────────────────

#[test]
fn respects_path_ignore_patterns() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec!["**/node_modules/**".to_owned(), "**/fixtures/**".to_owned()],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Ignored: in node_modules
    let ignored_fact = make_source_fact("node_modules/pkg/index.test.ts", &mut interner);
    let ignored_id = ignored_fact.file_id;
    facts.insert(ignored_fact);

    // Ignored: in fixtures
    let fixtures_fact = make_source_fact("tests/fixtures/helper.test.ts", &mut interner);
    let fixtures_id = fixtures_fact.file_id;
    facts.insert(fixtures_fact);

    // Matched: normal test file
    let matched_fact = make_source_fact("src/app.test.ts", &mut interner);
    let matched_id = matched_fact.file_id;
    facts.insert(matched_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: ignored_id,
        path: RootRelativePath::new("node_modules/pkg/index.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: fixtures_id,
        path: RootRelativePath::new("tests/fixtures/helper.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: matched_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let ignored_imports: Vec<_> = graph.imports(ignored_id).collect();
    let has_config_edge = ignored_imports.iter().any(|e| e.to == config_id);
    assert!(
        !has_config_edge,
        "test in node_modules should be excluded by pathIgnorePatterns"
    );

    let fixtures_imports: Vec<_> = graph.imports(fixtures_id).collect();
    let has_config_edge = fixtures_imports.iter().any(|e| e.to == config_id);
    assert!(
        !has_config_edge,
        "test in fixtures should be excluded by pathIgnorePatterns"
    );

    let matched_imports: Vec<_> = graph.imports(matched_id).collect();
    let has_config_edge = matched_imports.iter().any(|e| e.to == config_id);
    assert!(
        has_config_edge,
        "test outside ignored paths should link to config"
    );
}

// ─── Test 10: Resolves env files ─────────────────────────────────────────────

#[test]
fn resolves_env_files() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    // Add env file nodes that exist in the graph
    let env_id = add_node(&mut graph, ".env", &mut interner);
    let env_test_id = add_node(&mut graph, ".env.test", &mut interner);
    let env_test_local_id = add_node(&mut graph, ".env.test.local", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let config_imports: Vec<_> = graph.imports(config_id).collect();

    let has_env_edge = config_imports
        .iter()
        .any(|e| e.to == env_id && e.kind == EdgeKind::Resolved);
    assert!(has_env_edge, "config should have a resolved edge to .env");

    let has_env_test_edge = config_imports
        .iter()
        .any(|e| e.to == env_test_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_env_test_edge,
        "config should have a resolved edge to .env.test"
    );

    let has_env_test_local_edge = config_imports
        .iter()
        .any(|e| e.to == env_test_local_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_env_test_local_edge,
        "config should have a resolved edge to .env.test.local"
    );
}

// ─── Test 11: Env files only linked if they exist in graph ───────────────────

#[test]
fn env_files_only_linked_if_present() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    // Only .env exists, not .env.test or .env.test.local
    let env_id = add_node(&mut graph, ".env", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let config_imports: Vec<_> = graph.imports(config_id).collect();

    let has_env_edge = config_imports
        .iter()
        .any(|e| e.to == env_id && e.kind == EdgeKind::Resolved);
    assert!(has_env_edge, "config should link to .env that exists");

    // Should have exactly 1 env-related edge (only .env)
    // Plus no other file edges besides .env (preload is empty)
    assert_eq!(
        config_imports.len(),
        1,
        "only .env edge should be added (not .env.test or .env.test.local)"
    );
}

// ─── Test 12: Reducer name is "BunConfig" ────────────────────────────────────

#[test]
fn reducer_name() {
    let reducer = BunConfigReducer::new();
    assert_eq!(reducer.name(), "BunConfig");
}

// ─── Test 13: Env files relative to config dir ───────────────────────────────

#[test]
fn env_files_relative_to_config_dir() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("packages/ui/bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("packages/ui/bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    let env_id = add_node(&mut graph, "packages/ui/.env", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_env_edge = config_imports
        .iter()
        .any(|e| e.to == env_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_env_edge,
        "config in packages/ui should link to packages/ui/.env"
    );
}

// ─── Test 14: Root scoping relative to config dir ────────────────────────────

#[test]
fn root_scoping_relative_to_config_dir() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = BunTestConfig {
        preload: vec![],
        root: Some("src".to_owned()),
        path_ignore_patterns: vec![],
    };
    let config_fact = make_bun_config_fact("packages/ui/bunfig.toml", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Inside root (packages/ui/src/)
    let inside_fact = make_source_fact("packages/ui/src/Button.test.ts", &mut interner);
    let inside_id = inside_fact.file_id;
    facts.insert(inside_fact);

    // Outside root (packages/ui/lib/)
    let outside_fact = make_source_fact("packages/ui/lib/utils.test.ts", &mut interner);
    let outside_id = outside_fact.file_id;
    facts.insert(outside_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("packages/ui/bunfig.toml".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: inside_id,
        path: RootRelativePath::new("packages/ui/src/Button.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: outside_id,
        path: RootRelativePath::new("packages/ui/lib/utils.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let inside_imports: Vec<_> = graph.imports(inside_id).collect();
    assert!(
        inside_imports.iter().any(|e| e.to == config_id),
        "test inside packages/ui/src should link to config with root='src'"
    );

    let outside_imports: Vec<_> = graph.imports(outside_id).collect();
    assert!(
        !outside_imports.iter().any(|e| e.to == config_id),
        "test in packages/ui/lib should NOT link to config with root='src'"
    );
}
