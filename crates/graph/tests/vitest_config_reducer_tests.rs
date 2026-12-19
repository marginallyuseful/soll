//! Tests for VitestConfigReducer — verifies Vitest config graph reduction.
//!
//! The reducer reads `"vitest_config"` annotations from the facts map, resolves
//! file refs, creates test->config edges, adds external package edges, handles
//! environment mappings, in-source testing, and per-file environment directives.
//! Tests use synthetic data (pre-built FactsMap + ImportGraph) rather than
//! running the full pipeline.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::vitest_config::{VitestConfigReducer, VITEST_ALIASES};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_parser::types::ParsedFile;
use soll_resolver::alias::AliasMap;
use soll_vitest_config::types::{AliasEntry, ConfigFileRef, ConfigOption, VitestConfig};

/// Build an empty ParsedFile for testing.
fn empty_parsed_file(file_id: soll_core::FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        annotations: Annotations::new(),
    }
}

/// Build a minimal FileFact with a vitest_config annotation.
fn make_vitest_config_fact(path: &str, interner: &mut Interner, config: &VitestConfig) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&soll_facts::custom::vitest_config::VITEST_CONFIG, config);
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

/// Build a minimal FileFact WITHOUT a vitest_config annotation (a regular source file).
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

/// Build a source fact with a vitest_in_source annotation.
fn make_in_source_fact(path: &str, interner: &mut Interner) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(
        &soll_facts::custom::vitest_in_source::VITEST_IN_SOURCE,
        &true,
    );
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

/// Build a source fact with a vitest_environment annotation.
fn make_env_fact(path: &str, interner: &mut Interner, env: &str) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = soll_core::FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(
        &soll_facts::custom::vitest_in_source::VITEST_ENVIRONMENT,
        &env.to_owned(),
    );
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

/// Helper to build a default VitestConfig with only include patterns set.
fn default_vitest_config() -> VitestConfig {
    VitestConfig {
        file_refs: vec![],
        include: vec!["**/*.test.ts".to_owned()],
        exclude: vec![],
        include_source: vec![],
        benchmark_include: vec![],
        benchmark_exclude: vec![],
        typecheck_include: vec![],
        typecheck_exclude: vec![],
        resolve_aliases: vec![],
        test_aliases: vec![],
        projects: vec![],
        skipped: vec![],
    }
}

/// Helper to run the VitestConfigReducer over a prepared FactsMap + ImportGraph.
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
    let reducer = VitestConfigReducer::new();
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

// --- Test 1: No vitest configs -> no-op ---

#[test]
fn no_vitest_configs_is_noop() {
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
        "no-op: no edges should be added when no vitest configs exist"
    );
}

// --- Test 2: Single config with setupFiles creates edges ---

#[test]
fn single_config_with_setup_files_creates_edges() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::SetupFiles,
            specifier: "./setup.ts".to_owned(),
        }],
        include: vec!["**/*.test.ts".to_owned()],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // A test file that matches include
    let test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: test_id,
        path: RootRelativePath::new("src/app.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    // Also add the setup.ts file node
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
        "config should have a resolved edge to setup.ts"
    );

    // test -> config edge (Resolved)
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports
        .iter()
        .any(|e| e.to == config_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_config_edge,
        "test file matching include should have an edge to config"
    );

    // config -> vitest external edge
    let vitest_importers = graph.files_importing_external("vitest");
    assert!(
        vitest_importers.contains(&config_id),
        "config should have an external edge to 'vitest'"
    );
}

// --- Test 3: Bare specifier creates external edge ---

#[test]
fn bare_specifier_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Reporters,
            specifier: "vitest-sonar-reporter".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // config -> vitest-sonar-reporter external edge
    let reporter_importers = graph.files_importing_external("vitest-sonar-reporter");
    assert!(
        reporter_importers.contains(&config_id),
        "config should have an external edge to 'vitest-sonar-reporter'"
    );
}

// --- Test 4: Environment mapping — node environment is skipped ---

#[test]
fn environment_node_is_skipped() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Environment,
            specifier: "node".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // 'node' environment should NOT create any extra external edge beyond 'vitest' itself
    let config_imports: Vec<_> = graph.imports(config_id).collect();
    assert!(
        config_imports.is_empty(),
        "node environment should not create file edges"
    );
    // Only 'vitest' external edge, no environment package
    let vitest_importers = graph.files_importing_external("vitest");
    assert!(
        vitest_importers.contains(&config_id),
        "config still has vitest external edge"
    );
}

// --- Test 5: Environment mapping — jsdom creates external edge ---

#[test]
fn environment_jsdom_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Environment,
            specifier: "jsdom".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let jsdom_importers = graph.files_importing_external("jsdom");
    assert!(
        jsdom_importers.contains(&config_id),
        "jsdom environment should create external edge to 'jsdom'"
    );
}

// --- Test 6: Environment mapping — happy-dom creates external edge ---

#[test]
fn environment_happy_dom_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Environment,
            specifier: "happy-dom".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let happy_dom_importers = graph.files_importing_external("happy-dom");
    assert!(
        happy_dom_importers.contains(&config_id),
        "happy-dom environment should create external edge to 'happy-dom'"
    );
}

// --- Test 7: Environment mapping — edge-runtime maps to @edge-runtime/vm ---

#[test]
fn environment_edge_runtime_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Environment,
            specifier: "edge-runtime".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let edge_runtime_importers = graph.files_importing_external("@edge-runtime/vm");
    assert!(
        edge_runtime_importers.contains(&config_id),
        "edge-runtime environment should create external edge to '@edge-runtime/vm'"
    );
}

// --- Test 8: Environment mapping — custom environment maps to vitest-environment-{name} ---

#[test]
fn environment_custom_creates_prefixed_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::Environment,
            specifier: "miniflare".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let miniflare_importers = graph.files_importing_external("vitest-environment-miniflare");
    assert!(
        miniflare_importers.contains(&config_id),
        "custom environment 'miniflare' should create external edge to 'vitest-environment-miniflare'"
    );
}

// --- Test 9: Two configs in monorepo -> closest-config assignment ---

#[test]
fn monorepo_closest_config_assignment() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Root config
    let root_config = default_vitest_config();
    let root_config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &root_config);
    let root_config_id = root_config_fact.file_id;
    facts.insert(root_config_fact);

    // Package-level config
    let pkg_config = default_vitest_config();
    let pkg_config_fact =
        make_vitest_config_fact("packages/ui/vitest.config.ts", &mut interner, &pkg_config);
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
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: pkg_config_id,
        path: RootRelativePath::new("packages/ui/vitest.config.ts".to_owned()),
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
        "test in packages/ui should link to packages/ui/vitest.config.ts (closest config)"
    );
    let has_root_config = test_imports.iter().any(|e| e.to == root_config_id);
    assert!(
        !has_root_config,
        "test in packages/ui should NOT link to root vitest.config.ts"
    );

    // root test -> root config
    let root_test_imports: Vec<_> = graph.imports(root_test_id).collect();
    let has_root_config = root_test_imports.iter().any(|e| e.to == root_config_id);
    assert!(
        has_root_config,
        "test in src/ should link to root vitest.config.ts"
    );
}

// --- Test 10: include/exclude filtering ---

#[test]
fn include_exclude_filtering() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        include: vec!["**/*.test.ts".to_owned()],
        exclude: vec!["**/node_modules/**".to_owned()],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Matching file
    let test_fact = make_source_fact("src/app.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    // Non-matching file (not a test)
    let src_fact = make_source_fact("src/app.ts", &mut interner);
    let src_id = src_fact.file_id;
    facts.insert(src_fact);

    // Excluded file (in node_modules)
    let excluded_fact = make_source_fact("node_modules/pkg/index.test.ts", &mut interner);
    let excluded_id = excluded_fact.file_id;
    facts.insert(excluded_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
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
    graph.add_node(FileNode {
        file_id: excluded_id,
        path: RootRelativePath::new("node_modules/pkg/index.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // test file -> config
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        test_imports.iter().any(|e| e.to == config_id),
        "*.test.ts file should link to config"
    );

    // non-test file should NOT -> config
    let src_imports: Vec<_> = graph.imports(src_id).collect();
    assert!(
        !src_imports.iter().any(|e| e.to == config_id),
        "non-test file (app.ts) should NOT link to config"
    );

    // excluded file should NOT -> config
    let excluded_imports: Vec<_> = graph.imports(excluded_id).collect();
    assert!(
        !excluded_imports.iter().any(|e| e.to == config_id),
        "excluded file (node_modules) should NOT link to config"
    );
}

// --- Test 11: In-source test detection (import.meta.vitest + includeSource globs) ---

#[test]
fn in_source_test_with_include_source_globs() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        include_source: vec!["src/**/*.ts".to_owned()],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // File with vitest_in_source annotation that matches includeSource
    let in_source_fact = make_in_source_fact("src/utils.ts", &mut interner);
    let in_source_id = in_source_fact.file_id;
    facts.insert(in_source_fact);

    // File with vitest_in_source annotation but outside includeSource globs
    let outside_fact = make_in_source_fact("lib/helper.ts", &mut interner);
    let outside_id = outside_fact.file_id;
    facts.insert(outside_fact);

    // File without vitest_in_source annotation but matching includeSource
    let no_annotation_fact = make_source_fact("src/other.ts", &mut interner);
    let no_annotation_id = no_annotation_fact.file_id;
    facts.insert(no_annotation_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: in_source_id,
        path: RootRelativePath::new("src/utils.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: outside_id,
        path: RootRelativePath::new("lib/helper.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: no_annotation_id,
        path: RootRelativePath::new("src/other.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // in-source file matching includeSource -> config edge
    let in_source_imports: Vec<_> = graph.imports(in_source_id).collect();
    assert!(
        in_source_imports.iter().any(|e| e.to == config_id),
        "in-source test matching includeSource should link to config"
    );

    // in-source file NOT matching includeSource -> no config edge
    let outside_imports: Vec<_> = graph.imports(outside_id).collect();
    assert!(
        !outside_imports.iter().any(|e| e.to == config_id),
        "in-source test NOT matching includeSource should NOT link to config"
    );

    // file without vitest_in_source -> no config edge (unless it matches test include)
    let no_annotation_imports: Vec<_> = graph.imports(no_annotation_id).collect();
    assert!(
        !no_annotation_imports.iter().any(|e| e.to == config_id),
        "file without vitest_in_source annotation should NOT link to config via in-source path"
    );
}

// --- Test 12: Per-file environment directive -> external edge ---

#[test]
fn per_file_environment_directive_creates_external_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = default_vitest_config();
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // File with per-file jsdom environment directive
    let env_fact = make_env_fact("src/dom.test.ts", &mut interner, "jsdom");
    let env_id = env_fact.file_id;
    facts.insert(env_fact);

    // File with per-file happy-dom environment directive
    let happy_fact = make_env_fact("src/happy.test.ts", &mut interner, "happy-dom");
    let happy_id = happy_fact.file_id;
    facts.insert(happy_fact);

    // File with per-file edge-runtime environment directive
    let edge_fact = make_env_fact("src/edge.test.ts", &mut interner, "edge-runtime");
    let edge_id = edge_fact.file_id;
    facts.insert(edge_fact);

    // File with per-file custom environment directive
    let custom_fact = make_env_fact("src/custom.test.ts", &mut interner, "miniflare");
    let custom_id = custom_fact.file_id;
    facts.insert(custom_fact);

    // File with per-file node environment directive (should be skipped)
    let node_fact = make_env_fact("src/node.test.ts", &mut interner, "node");
    let node_id = node_fact.file_id;
    facts.insert(node_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: env_id,
        path: RootRelativePath::new("src/dom.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: happy_id,
        path: RootRelativePath::new("src/happy.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: edge_id,
        path: RootRelativePath::new("src/edge.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: custom_id,
        path: RootRelativePath::new("src/custom.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: node_id,
        path: RootRelativePath::new("src/node.test.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // jsdom -> external edge to 'jsdom'
    let jsdom_importers = graph.files_importing_external("jsdom");
    assert!(
        jsdom_importers.contains(&env_id),
        "per-file jsdom directive should create external edge to 'jsdom'"
    );

    // happy-dom -> external edge to 'happy-dom'
    let happy_dom_importers = graph.files_importing_external("happy-dom");
    assert!(
        happy_dom_importers.contains(&happy_id),
        "per-file happy-dom directive should create external edge to 'happy-dom'"
    );

    // edge-runtime -> external edge to '@edge-runtime/vm'
    let edge_runtime_importers = graph.files_importing_external("@edge-runtime/vm");
    assert!(
        edge_runtime_importers.contains(&edge_id),
        "per-file edge-runtime directive should create external edge to '@edge-runtime/vm'"
    );

    // custom -> external edge to 'vitest-environment-miniflare'
    let miniflare_importers = graph.files_importing_external("vitest-environment-miniflare");
    assert!(
        miniflare_importers.contains(&custom_id),
        "per-file custom directive should create external edge to 'vitest-environment-miniflare'"
    );

    // node -> no extra external edge (beyond vitest)
    // node environment is built-in, no package needed
}

// --- Test 13: Benchmark glob matching ---

#[test]
fn benchmark_glob_matching() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        benchmark_include: vec!["**/*.bench.ts".to_owned()],
        benchmark_exclude: vec!["**/node_modules/**".to_owned()],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Matching benchmark file
    let bench_fact = make_source_fact("src/sort.bench.ts", &mut interner);
    let bench_id = bench_fact.file_id;
    facts.insert(bench_fact);

    // Non-matching file
    let src_fact = make_source_fact("src/sort.ts", &mut interner);
    let src_id = src_fact.file_id;
    facts.insert(src_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: bench_id,
        path: RootRelativePath::new("src/sort.bench.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: src_id,
        path: RootRelativePath::new("src/sort.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // benchmark file -> config
    let bench_imports: Vec<_> = graph.imports(bench_id).collect();
    assert!(
        bench_imports.iter().any(|e| e.to == config_id),
        "benchmark file matching benchmark_include should link to config"
    );

    // non-benchmark file should NOT -> config (it's not a test either)
    let src_imports: Vec<_> = graph.imports(src_id).collect();
    assert!(
        !src_imports.iter().any(|e| e.to == config_id),
        "non-benchmark file should NOT link to config"
    );
}

// --- Test 14: Typecheck glob matching ---

#[test]
fn typecheck_glob_matching() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        typecheck_include: vec!["**/*.typetest.ts".to_owned()],
        typecheck_exclude: vec![],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    // Matching typecheck file
    let typecheck_fact = make_source_fact("src/types.typetest.ts", &mut interner);
    let typecheck_id = typecheck_fact.file_id;
    facts.insert(typecheck_fact);

    // Non-matching file
    let src_fact = make_source_fact("src/types.ts", &mut interner);
    let src_id = src_fact.file_id;
    facts.insert(src_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: typecheck_id,
        path: RootRelativePath::new("src/types.typetest.ts".to_owned()),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: src_id,
        path: RootRelativePath::new("src/types.ts".to_owned()),
        annotations: Annotations::new(),
    });

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // typecheck file -> config
    let typecheck_imports: Vec<_> = graph.imports(typecheck_id).collect();
    assert!(
        typecheck_imports.iter().any(|e| e.to == config_id),
        "typecheck file matching typecheck_include should link to config"
    );

    // non-typecheck file should NOT -> config
    let src_imports: Vec<_> = graph.imports(src_id).collect();
    assert!(
        !src_imports.iter().any(|e| e.to == config_id),
        "non-typecheck file should NOT link to config"
    );
}

// --- Test 15: Reducer name is "VitestConfig" ---

#[test]
fn reducer_name() {
    let reducer = VitestConfigReducer::new();
    assert_eq!(reducer.name(), "VitestConfig");
}

// --- Test 16: Config change affects all tests ---

#[test]
fn config_change_affects_all_tests() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = default_vitest_config();
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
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
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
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

    // Both tests point to config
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

// --- Test 17: GlobalSetup relative file ref creates edge ---

#[test]
fn global_setup_relative_creates_edge() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let config = VitestConfig {
        file_refs: vec![ConfigFileRef {
            option: ConfigOption::GlobalSetup,
            specifier: "./global-setup.ts".to_owned(),
        }],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    let config_id = config_fact.file_id;
    facts.insert(config_fact);

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: config_id,
        path: RootRelativePath::new("vitest.config.ts".to_owned()),
        annotations: Annotations::new(),
    });
    let setup_id = add_node(&mut graph, "global-setup.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let config_imports: Vec<_> = graph.imports(config_id).collect();
    let has_setup_edge = config_imports
        .iter()
        .any(|e| e.to == setup_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_setup_edge,
        "config should have a resolved edge to global-setup.ts"
    );
}

// --- Test 18: Alias annotation follows the project that includes the file ---

#[test]
fn alias_annotation_uses_the_project_that_includes_the_file() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let project_with_alias = |include: &str, find: &str, replacement: &str| VitestConfig {
        include: vec![include.to_owned()],
        resolve_aliases: vec![AliasEntry {
            find: find.to_owned(),
            replacement: replacement.to_owned(),
        }],
        ..default_vitest_config()
    };
    let config = VitestConfig {
        projects: vec![
            project_with_alias("app/**/*.test.ts", "@app", "./app"),
            project_with_alias("scene/**/*.test.ts", "@scene", "./scene"),
        ],
        ..default_vitest_config()
    };
    let config_fact = make_vitest_config_fact("vitest.config.ts", &mut interner, &config);
    facts.insert(config_fact);
    let app_fact = make_source_fact("app/a.test.ts", &mut interner);
    facts.insert(app_fact);
    let scene_fact = make_source_fact("scene/b.test.ts", &mut interner);
    facts.insert(scene_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.config.ts", &mut interner);
    let app_id = add_node(&mut graph, "app/a.test.ts", &mut interner);
    let scene_id = add_node(&mut graph, "scene/b.test.ts", &mut interner);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    let alias_finds = |id: soll_core::FileId| -> Vec<String> {
        let map: AliasMap = graph
            .node(id)
            .and_then(|node| node.annotations.get(&VITEST_ALIASES))
            .expect("vitest_aliases annotation");
        map.entries.iter().map(|entry| entry.find.clone()).collect()
    };
    assert_eq!(alias_finds(app_id), vec!["@app".to_owned()]);
    assert_eq!(alias_finds(scene_id), vec!["@scene".to_owned()]);
}
