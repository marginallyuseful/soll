//! Tests for JestConfigReducer — verifies Jest config graph reduction.
//!
//! The reducer reads `"jest_config"` annotations from the facts map, resolves
//! file refs, creates test->config edges, and adds external package edges.
//! Tests use synthetic data (pre-built FactsMap + ImportGraph) rather than
//! running the full pipeline.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::jest_config::JestConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_jest_config::types::{ConfigFileRef, ConfigOption, JestConfig};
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

/// Build a minimal FileFact with a jest_config annotation.
fn make_jest_config_fact(path: &str, interner: &mut Interner, config: &JestConfig) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set("jest_config", config);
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

/// Build a minimal FileFact WITHOUT a jest_config annotation (a regular source file).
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

/// Helper to run the JestConfigReducer over a prepared FactsMap + ImportGraph.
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
    let reducer = JestConfigReducer::new();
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

// ─── Test 1: No jest configs → no-op ──────────────────────────────────────────

#[test]
fn no_jest_configs_is_noop() {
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
        "no-op: no edges should be added when no jest configs exist"
    );
}

// ─── Test 2: Single config with globalSetup ───────────────────────────────────

#[test]
fn single_config_with_global_setup_creates_edges() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Config with globalSetup pointing to a relative file
    let config = JestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::GlobalSetup,
            specifier: "./setup.js".to_owned(),
        }],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // A test file that matches testMatch
    let test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Build graph with nodes
    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    // Also add the setup.js file node
    let setup_id = add_node(&mut graph, "setup.js", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // config -> setup.js edge (Resolved)
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_setup_edge = config_imports
        .iter()
        .any(|e| e.to == setup_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_setup_edge,
        "config should have a resolved edge to setup.js"
    );

    // test -> config edge (Resolved)
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports
        .iter()
        .any(|e| e.to == config_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_config_edge,
        "test file matching testMatch should have an edge to config"
    );

    // config -> jest external edge
    let jest_importers = graph.files_importing_external("jest");
    assert!(
        jest_importers.contains(&config_id),
        "config should have an external edge to 'jest'"
    );
}

// ─── Test 3: Bare specifier creates external edge ─────────────────────────────

#[test]
fn bare_specifier_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Transform,
            specifier: "@swc/jest".to_owned(),
        }],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // config -> @swc/jest external edge
    let swc_importers = graph.files_importing_external("@swc/jest");
    assert!(
        swc_importers.contains(&config_id),
        "config should have an external edge to '@swc/jest'"
    );
}

// ─── Test 4: Two configs in monorepo → closest-config assignment ──────────────

#[test]
fn monorepo_closest_config_assignment() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Root config
    let root_config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let root_config_fact = make_jest_config_fact("jest.config.js", &mut interner, &root_config);
    let root_config_id = root_config_fact.file_id;
    facts.insert(root_config_fact);

    // Package-level config
    let pkg_config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let pkg_config_fact =
        make_jest_config_fact("packages/ui/jest.config.js", &mut interner, &pkg_config);
    let pkg_config_id = pkg_config_fact.file_id;
    facts.insert(pkg_config_fact);

    // A test file in packages/ui
    let test_fact = make_source_fact("packages/ui/src/Button.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // A test file in root
    let root_test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let root_test_id = root_test_fact.file_id;
    facts.insert(root_test_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: root_config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: pkg_config_id,
        path: RootRelativePath::new("packages/ui/jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test_id,
        path: RootRelativePath::new("packages/ui/src/Button.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: root_test_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // packages/ui test -> packages/ui config (closer)
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_pkg_config = test_imports.iter().any(|e| e.to == pkg_config_id);
    assert!(
        has_pkg_config,
        "test in packages/ui should link to packages/ui/jest.config.js (closest config)"
    );
    let has_root_config = test_imports.iter().any(|e| e.to == root_config_id);
    assert!(
        !has_root_config,
        "test in packages/ui should NOT link to root jest.config.js"
    );

    // root test -> root config
    let root_test_imports: Vec<_> = graph.imports(root_test_id).collect();
    let has_root_config = root_test_imports.iter().any(|e| e.to == root_config_id);
    assert!(
        has_root_config,
        "test in src/ should link to root jest.config.js"
    );
}

// ─── Test 5: testMatch filtering ──────────────────────────────────────────────

#[test]
fn test_match_filtering_only_matching_files() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Matching file
    let test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Non-matching file
    let src_fact = make_source_fact("src/app.ts", &mut interner);
    let src_id = src_fact.file_id;
    facts.insert(src_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: src_id,
        path: RootRelativePath::new("src/app.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test file -> config
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports.iter().any(|e| e.to == config_id);
    assert!(has_config_edge, "*.test.ts file should link to config");

    // non-test file should NOT -> config
    let src_imports: Vec<_> = graph.imports(src_id).collect();
    let has_config_edge = src_imports.iter().any(|e| e.to == config_id);
    assert!(
        !has_config_edge,
        "non-test file (app.ts) should NOT link to config"
    );
}

// ─── Test 6: Config with relative preset ──────────────────────────────────────

#[test]
fn config_with_relative_preset_creates_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Preset,
            specifier: "./jest-preset.js".to_owned(),
        }],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    // Add preset node
    let preset_id = add_node(&mut graph, "jest-preset.js", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // config -> preset edge
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_preset_edge = config_imports
        .iter()
        .any(|e| e.to == preset_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_preset_edge,
        "config should have a resolved edge to relative preset"
    );
}

// ─── Test 7: Config change affects all tests ──────────────────────────────────

#[test]
fn config_change_affects_all_tests() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let test1_fact = make_source_fact("src/a.test.ts", &mut interner);
    let test1_id = test1_fact.file_id;
    facts.insert(test1_fact);

    let test2_fact = make_source_fact("src/b.test.ts", &mut interner);
    let test2_id = test2_fact.file_id;
    facts.insert(test2_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test1_id,
        path: RootRelativePath::new("src/a.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test2_id,
        path: RootRelativePath::new("src/b.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // Both tests point to config — so if config changes, both are affected via reverse edges
    let test1_imports: Vec<_> = graph.imports(test1_id).collect();
    let test2_imports: Vec<_> = graph.imports(test2_id).collect();

    assert!(
        test1_imports.iter().any(|e| e.to == config_id),
        "test1 should link to config"
    );
    assert!(
        test2_imports.iter().any(|e| e.to == config_id),
        "test2 should link to config"
    );
}

// ─── Test 8: testPathIgnorePatterns filters out matching tests ────────────────

#[test]
fn test_path_ignore_patterns_excludes_matching_files() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec!["node_modules".to_owned()],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Test in node_modules should be ignored
    let ignored_fact = make_source_fact("node_modules/pkg/index.test.ts", &mut interner);
    let ignored_id = ignored_fact.file_id;
    facts.insert(ignored_fact);

    // Test outside node_modules should match
    let matched_fact = make_source_fact("src/app.test.ts", &mut interner);
    let matched_id = matched_fact.file_id;
    facts.insert(matched_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: ignored_id,
        path: RootRelativePath::new("node_modules/pkg/index.test.ts".to_owned()),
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

    // Ignored test should NOT have config edge
    let ignored_imports: Vec<_> = graph.imports(ignored_id).collect();
    let has_config_edge = ignored_imports.iter().any(|e| e.to == config_id);
    assert!(
        !has_config_edge,
        "test in node_modules should be excluded by testPathIgnorePatterns"
    );

    // Matched test should have config edge
    let matched_imports: Vec<_> = graph.imports(matched_id).collect();
    let has_config_edge = matched_imports.iter().any(|e| e.to == config_id);
    assert!(
        has_config_edge,
        "test outside node_modules should link to config"
    );
}

// ─── Test 9: Bare specifier preset → external edge ───────────────────────────

#[test]
fn bare_specifier_preset_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = JestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Preset,
            specifier: "ts-jest".to_owned(),
        }],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    let config_fact = make_jest_config_fact("jest.config.js", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("jest.config.js".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // Preset that isn't a workspace package → external edge
    let ts_jest_importers = graph.files_importing_external("ts-jest");
    assert!(
        ts_jest_importers.contains(&config_id),
        "bare specifier preset should create external edge to 'ts-jest'"
    );
}

// ─── Test 10: Reducer name is "JestConfig" ────────────────────────────────────

#[test]
fn reducer_name() {
    let reducer = JestConfigReducer::new();
    assert_eq!(reducer.name(), "JestConfig");
}

// ─── Test: Many configs → correct closest-config assignment ──────────────────

#[test]
fn many_configs_closest_assignment() {
    // Simulates a monorepo with 100 jest configs to verify O(1) lookup correctness.
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Create 100 package-level configs.
    let mut config_ids = Vec::new();
    for i in 0..100 {
        let config_path = format!("packages/pkg-{i}/jest.config.ts");
        let config = JestConfig {
            file_refs: vec![],
            test_match: vec!["**/*.test.ts".to_owned()],
            test_path_ignore_patterns: vec![],
            skipped: vec![],
        };
        let fact = make_jest_config_fact(&config_path, &mut interner, &config);
        let cid = fact.file_id;
        config_ids.push((i, cid));
        graph.add_node(FileNode {
            file_id: cid,
            path: RootRelativePath::new(config_path),
            annotations: Annotations::new(),
        });
        facts.insert(fact);
    }

    // Create test files in package 42 and package 99.
    let test42_fact = make_source_fact("packages/pkg-42/src/Foo.test.ts", &mut interner);
    let test42_id = test42_fact.file_id;
    graph.add_node(FileNode {
        file_id: test42_id,
        path: RootRelativePath::new("packages/pkg-42/src/Foo.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    facts.insert(test42_fact);

    let test99_fact = make_source_fact("packages/pkg-99/src/Bar.test.ts", &mut interner);
    let test99_id = test99_fact.file_id;
    graph.add_node(FileNode {
        file_id: test99_id,
        path: RootRelativePath::new("packages/pkg-99/src/Bar.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    facts.insert(test99_fact);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // Test in pkg-42 should link to pkg-42's config.
    let cfg42_id = config_ids.iter().find(|(i, _)| *i == 42).unwrap().1;
    let imports42: Vec<_> = graph.imports(test42_id).collect();
    assert!(
        imports42.iter().any(|e| e.to == cfg42_id),
        "test in pkg-42 should link to pkg-42/jest.config.ts"
    );

    // Test in pkg-99 should link to pkg-99's config.
    let cfg99_id = config_ids.iter().find(|(i, _)| *i == 99).unwrap().1;
    let imports99: Vec<_> = graph.imports(test99_id).collect();
    assert!(
        imports99.iter().any(|e| e.to == cfg99_id),
        "test in pkg-99 should link to pkg-99/jest.config.ts"
    );
}
