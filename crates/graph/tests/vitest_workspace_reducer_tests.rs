//! Tests for VitestConfigReducer workspace project resolution.
//!
//! Verifies that the reducer reads `"vitest_workspace"` annotations, expands
//! project globs against the file set, resolves directories to vitest config
//! files, creates workspace->project config edges, and treats inline configs
//! as standalone vitest configs with the workspace directory as config_dir.

use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::vitest_config::VitestConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_parser::types::ParsedFile;
use soll_vitest_config::types::{VitestConfig, VitestWorkspace};

/// Build an empty ParsedFile for testing.
fn empty_parsed_file(file_id: FileId) -> ParsedFile {
    ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        annotations: Annotations::new(),
    }
}

/// Build a minimal FileFact with a `vitest_workspace` annotation.
fn make_workspace_fact(
    path: &str,
    interner: &mut Interner,
    workspace: &VitestWorkspace,
) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(
        &soll_facts::custom::vitest_config::VITEST_WORKSPACE,
        workspace,
    );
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

/// Build a minimal FileFact with a `vitest_config` annotation.
fn make_vitest_config_fact(path: &str, interner: &mut Interner, config: &VitestConfig) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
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

/// Build a minimal FileFact WITHOUT any vitest annotation (a regular source file).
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
        scope_uncertain: false,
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

/// Helper to run the VitestConfigReducer with a file set.
fn run_reducer_with_file_set(
    facts: &FactsMap,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    fs: &MemoryFs,
    topology: &WorkspaceTopology,
    file_set: &FxHashSet<String>,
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
        file_set: Some(file_set),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.reduce(&mut ctx);
}

// =============================================================================
// Test 1: Workspace with string globs resolving to project directories
// =============================================================================

#[test]
fn vitest_workspace_reducer_glob_resolves_to_project_config() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Workspace at root with glob "packages/*"
    let workspace = VitestWorkspace {
        project_globs: vec!["packages/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    // Project config in packages/ui
    let project_config = default_vitest_config();
    let proj_fact = make_vitest_config_fact(
        "packages/ui/vitest.config.ts",
        &mut interner,
        &project_config,
    );
    let proj_config_id = proj_fact.file_id;
    facts.insert(proj_fact);

    // A test file inside packages/ui
    let test_fact = make_source_fact("packages/ui/src/button.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "packages/ui/vitest.config.ts", &mut interner);
    add_node(&mut graph, "packages/ui/src/button.test.ts", &mut interner);

    // Build a file set that includes the project directory contents
    let mut file_set = FxHashSet::default();
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.insert("packages/ui/vitest.config.ts".to_owned());
    file_set.insert("packages/ui/src/button.test.ts".to_owned());

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    // workspace -> project config edge (Resolved)
    let ws_imports: Vec<_> = graph.imports(ws_id).collect();
    let has_project_edge = ws_imports
        .iter()
        .any(|e| e.to == proj_config_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_project_edge,
        "workspace should have a Resolved edge to the project config file"
    );

    // test -> project config edge (Resolved) — test assignment
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_config_edge = test_imports
        .iter()
        .any(|e| e.to == proj_config_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_config_edge,
        "test file should be assigned to the project config"
    );
}

// =============================================================================
// Test 2: Workspace->config edges are created for multiple projects
// =============================================================================

#[test]
fn vitest_workspace_reducer_creates_edges_for_multiple_projects() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let workspace = VitestWorkspace {
        project_globs: vec!["packages/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    // Two project configs
    let config_a = default_vitest_config();
    let fact_a = make_vitest_config_fact("packages/ui/vitest.config.ts", &mut interner, &config_a);
    let config_a_id = fact_a.file_id;
    facts.insert(fact_a);

    let config_b = default_vitest_config();
    let fact_b = make_vitest_config_fact("packages/lib/vitest.config.ts", &mut interner, &config_b);
    let config_b_id = fact_b.file_id;
    facts.insert(fact_b);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "packages/ui/vitest.config.ts", &mut interner);
    add_node(&mut graph, "packages/lib/vitest.config.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.insert("packages/ui/vitest.config.ts".to_owned());
    file_set.insert("packages/lib/vitest.config.ts".to_owned());

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    let ws_imports: Vec<_> = graph.imports(ws_id).collect();
    let has_edge_a = ws_imports
        .iter()
        .any(|e| e.to == config_a_id && e.kind == EdgeKind::Resolved);
    let has_edge_b = ws_imports
        .iter()
        .any(|e| e.to == config_b_id && e.kind == EdgeKind::Resolved);

    assert!(
        has_edge_a,
        "workspace should have a Resolved edge to packages/ui config"
    );
    assert!(
        has_edge_b,
        "workspace should have a Resolved edge to packages/lib config"
    );
}

// =============================================================================
// Test 3: Inline projects treated as standalone configs
// =============================================================================

#[test]
fn vitest_workspace_reducer_inline_projects_as_standalone_configs() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let inline_config = VitestConfig {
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
        scope_uncertain: false,
    };

    let workspace = VitestWorkspace {
        project_globs: vec![],
        inline_projects: vec![inline_config],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let _ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    // A test file that should match the inline config's include pattern
    let test_fact = make_source_fact("src/utils.test.ts", &mut interner);
    let test_id = test_fact.file_id;
    facts.insert(test_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "src/utils.test.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.insert("src/utils.test.ts".to_owned());

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    // The inline config should produce a vitest external edge on the workspace node
    let vitest_importers = graph.files_importing_external("vitest");
    assert!(
        !vitest_importers.is_empty(),
        "inline project should cause a vitest external edge"
    );

    // The test file should be linked to the workspace node (acting as config)
    // since the inline config's config_dir is the workspace's parent dir ("")
    let test_imports: Vec<_> = graph.imports(test_id).collect();
    assert!(
        !test_imports.is_empty(),
        "test file should be assigned to the inline project config"
    );
}

#[test]
fn vitest_workspace_reducer_inline_projects_link_the_union_of_their_includes() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let workspace = VitestWorkspace {
        project_globs: vec![],
        inline_projects: vec![
            VitestConfig {
                include: vec!["app/**/*.test.ts".to_owned()],
                ..default_vitest_config()
            },
            VitestConfig {
                include: vec!["scene/**/*.test.ts".to_owned()],
                ..default_vitest_config()
            },
        ],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    let app_fact = make_source_fact("app/format.test.ts", &mut interner);
    let app_id = app_fact.file_id;
    facts.insert(app_fact);
    let scene_fact = make_source_fact("scene/loader.test.ts", &mut interner);
    let scene_id = scene_fact.file_id;
    facts.insert(scene_fact);
    let other_fact = make_source_fact("other/format.test.ts", &mut interner);
    let other_id = other_fact.file_id;
    facts.insert(other_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "app/format.test.ts", &mut interner);
    add_node(&mut graph, "scene/loader.test.ts", &mut interner);
    add_node(&mut graph, "other/format.test.ts", &mut interner);

    let file_set = FxHashSet::default();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    let links_to_workspace = |id: FileId| graph.imports(id).any(|e| e.to == ws_id);
    assert!(
        links_to_workspace(app_id),
        "app test matches the first project"
    );
    assert!(
        links_to_workspace(scene_id),
        "scene test matches the second project"
    );
    assert!(
        !links_to_workspace(other_id),
        "no project includes the other test"
    );
}

// =============================================================================
// Test 4: Test assignment per project config
// =============================================================================

#[test]
fn vitest_workspace_reducer_test_assigned_to_closest_project_config() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let workspace = VitestWorkspace {
        project_globs: vec!["packages/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    facts.insert(ws_fact);

    // Two project configs with different include patterns
    let config_ui = VitestConfig {
        include: vec!["**/*.test.ts".to_owned()],
        ..default_vitest_config()
    };
    let fact_ui =
        make_vitest_config_fact("packages/ui/vitest.config.ts", &mut interner, &config_ui);
    let config_ui_id = fact_ui.file_id;
    facts.insert(fact_ui);

    let config_lib = VitestConfig {
        include: vec!["**/*.test.ts".to_owned()],
        ..default_vitest_config()
    };
    let fact_lib =
        make_vitest_config_fact("packages/lib/vitest.config.ts", &mut interner, &config_lib);
    let config_lib_id = fact_lib.file_id;
    facts.insert(fact_lib);

    // Test files in each project
    let test_ui_fact = make_source_fact("packages/ui/src/button.test.ts", &mut interner);
    let test_ui_id = test_ui_fact.file_id;
    facts.insert(test_ui_fact);

    let test_lib_fact = make_source_fact("packages/lib/src/utils.test.ts", &mut interner);
    let test_lib_id = test_lib_fact.file_id;
    facts.insert(test_lib_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "packages/ui/vitest.config.ts", &mut interner);
    add_node(&mut graph, "packages/lib/vitest.config.ts", &mut interner);
    add_node(&mut graph, "packages/ui/src/button.test.ts", &mut interner);
    add_node(&mut graph, "packages/lib/src/utils.test.ts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.insert("packages/ui/vitest.config.ts".to_owned());
    file_set.insert("packages/lib/vitest.config.ts".to_owned());
    file_set.insert("packages/ui/src/button.test.ts".to_owned());
    file_set.insert("packages/lib/src/utils.test.ts".to_owned());

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    // UI test -> UI config
    let ui_test_imports: Vec<_> = graph.imports(test_ui_id).collect();
    let ui_assigned_correctly = ui_test_imports
        .iter()
        .any(|e| e.to == config_ui_id && e.kind == EdgeKind::Resolved);
    assert!(
        ui_assigned_correctly,
        "UI test should be assigned to the UI project config"
    );

    // lib test -> lib config
    let lib_test_imports: Vec<_> = graph.imports(test_lib_id).collect();
    let lib_assigned_correctly = lib_test_imports
        .iter()
        .any(|e| e.to == config_lib_id && e.kind == EdgeKind::Resolved);
    assert!(
        lib_assigned_correctly,
        "lib test should be assigned to the lib project config"
    );
}

// =============================================================================
// Test 5: Workspace with no matching globs produces no project edges
// =============================================================================

#[test]
fn vitest_workspace_reducer_no_matching_globs_no_project_edges() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    let workspace = VitestWorkspace {
        project_globs: vec!["nonexistent/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);

    let file_set = FxHashSet::default();

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    let ws_imports: Vec<_> = graph.imports(ws_id).collect();
    assert!(
        ws_imports.is_empty(),
        "workspace with no matching globs should have no outgoing edges"
    );
}

// =============================================================================
// Test 6: find_config_in_dir discovers vitest.config.ts in a matched directory
// =============================================================================

#[test]
fn vitest_workspace_reducer_find_config_in_dir_ts() {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();

    // Workspace glob matches "apps/*"
    let workspace = VitestWorkspace {
        project_globs: vec!["apps/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let ws_fact = make_workspace_fact("vitest.workspace.ts", &mut interner, &workspace);
    let ws_id = ws_fact.file_id;
    facts.insert(ws_fact);

    // Project config as .mts extension
    let project_config = default_vitest_config();
    let proj_fact =
        make_vitest_config_fact("apps/web/vitest.config.mts", &mut interner, &project_config);
    let proj_id = proj_fact.file_id;
    facts.insert(proj_fact);

    let mut graph = ImportGraph::new();
    add_node(&mut graph, "vitest.workspace.ts", &mut interner);
    add_node(&mut graph, "apps/web/vitest.config.mts", &mut interner);

    let mut file_set = FxHashSet::default();
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.insert("apps/web/vitest.config.mts".to_owned());

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer_with_file_set(&facts, &mut graph, &mut interner, &fs, &topology, &file_set);

    let ws_imports: Vec<_> = graph.imports(ws_id).collect();
    let has_edge = ws_imports
        .iter()
        .any(|e| e.to == proj_id && e.kind == EdgeKind::Resolved);
    assert!(
        has_edge,
        "workspace should find vitest.config.mts in apps/web directory"
    );
}
