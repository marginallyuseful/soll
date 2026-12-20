//! End-to-end integration tests for Bun test configuration dependency propagation.
//!
//! Exercises the full pipeline (fact extraction -> base graph -> reducer pipeline ->
//! affected set computation) to verify that `bunfig.toml` preload scripts, direct
//! imports, and `mock.module()` severing work correctly through the config star
//! topology.
//!
//! Each scenario uses an in-memory VFS with fixture files, builds the graph via
//! [`FactsPipelineBuilder`], and then computes [`AffectedSet`] to verify
//! propagation behaviour.

use std::path::{Path, PathBuf};

use soll_core::config::SollConfig;
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;
use soll_graph::SelectionTask;
use soll_plugin::registry::PluginRegistry;

// --- Helpers ----------------------------------------------------------------

/// Builds an import graph from fixture files using the full pipeline.
///
/// Uses `PluginRegistry::with_defaults()` to obtain both the fact collector
/// registry and plugin reducers (including `BunConfigReducer`). Returns the
/// graph and interner for subsequent assertions.
fn build_graph(
    root: &Path,
    fs: &MemoryFs,
    files: &[PathBuf],
) -> (ImportGraph, soll_core::Interner) {
    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let plugin_registry = PluginRegistry::new().with_defaults();
    let registry = plugin_registry.build_fact_registry();
    let plugin_reducers = plugin_registry.build_reducers();
    let input = PipelineInput {
        files,
        root,
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_registry(registry)
        .with_pipeline(compose_pipeline(&SollConfig::default(), plugin_reducers))
        .build(&input, &mut ReducerCache::new());
    (result.graph, result.interner)
}

/// Resolves a root-relative path to a [`FileId`] via the interner.
///
/// Panics if the path was not interned during graph construction, which
/// indicates a fixture setup error.
fn file_id(interner: &soll_core::Interner, rel_path: &str) -> FileId {
    let intern_id = interner.lookup(rel_path).unwrap_or_else(|| {
        panic!(
            "path '{}' not found in interner -- was it included in the files list?",
            rel_path
        )
    });
    FileId::new(intern_id)
}

/// Returns `true` if the given root-relative path is in the affected set.
///
/// Convenience wrapper that combines interner lookup with affected-set membership.
fn is_affected(affected: &AffectedSet, interner: &soll_core::Interner, rel_path: &str) -> bool {
    let id = file_id(interner, rel_path);
    affected.is_affected(id)
}

// --- Scenario 1: preload change affects all tests ---------------------------

/// Verifies that changing a preload script propagates to all test files
/// governed by the bunfig.toml config, regardless of whether they directly
/// import it.
///
/// The graph topology is:
///   bunfig.toml -> setup.ts (preload)
///   a.test.ts -> bunfig.toml (via bun test pattern matching)
///   b.test.ts -> bunfig.toml (via bun test pattern matching)
///   a.test.ts -> a.ts (direct import)
///
/// Changing `setup.ts` should affect both test files because bunfig.toml
/// depends on setup.ts (via preload) and both tests depend on bunfig.toml.
#[test]
fn preload_change_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/bunfig.toml",
        "[test]\npreload = [\"./setup.ts\"]\n",
    );
    fs.add_file("/project/setup.ts", "export function setupEnv() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/bunfig.toml".into(),
        "/project/setup.ts".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/a.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "setup.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected when preload script changes"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected when preload script changes"
    );
}

// --- Scenario 2: source change only affects importing test ------------------

/// Verifies that changing a source file only affects tests that directly or
/// transitively import it -- not all tests in the project.
///
/// `a.ts` is imported by `a.test.ts` but not by `b.test.ts`, so changing
/// `a.ts` should only affect `a.test.ts`.
#[test]
fn source_change_only_affects_importing_test() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/bunfig.toml",
        "[test]\npreload = [\"./setup.ts\"]\n",
    );
    fs.add_file("/project/setup.ts", "export function setupEnv() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/bunfig.toml".into(),
        "/project/setup.ts".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/a.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/a.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected (it imports a.ts)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should NOT be affected (it does not import a.ts)"
    );
}

// --- Scenario 3: mock.module severs edge ------------------------------------

/// Verifies that `mock.module("./db", ...)` severs the dependency edge from
/// the test file to `./db`, so changes to `db.ts` do NOT mark the mocking
/// test as affected.
///
/// The graph topology is:
///   bunfig.toml (config)
///   a.test.ts -> bunfig.toml (via bun test pattern matching)
///   a.test.ts -> db.ts (direct import, but SEVERED by mock.module)
///   b.test.ts -> bunfig.toml (via bun test pattern matching)
///   b.test.ts -> db.ts (direct import, NOT mocked)
///
/// Changing `db.ts` should affect `b.test.ts` (real import) but NOT
/// `a.test.ts` (mocked import).
#[test]
fn mock_module_severs_edge() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file("/project/bunfig.toml", "[test]\n");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { query } from './db';\nimport { mock } from 'bun:test';\nmock.module('./db', () => ({ query: () => [] }));\ntest('a', () => {});",
    );
    fs.add_file(
        "/project/src/b.test.ts",
        "import { query } from './db';\ntest('b', () => { query(); });",
    );
    fs.add_file(
        "/project/src/db.ts",
        "export function query() { return []; }",
    );

    let files: Vec<PathBuf> = vec![
        "/project/bunfig.toml".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/db.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/db.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        !is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should NOT be affected (it mocks ./db via mock.module)"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected (it imports db.ts without mocking)"
    );
}
