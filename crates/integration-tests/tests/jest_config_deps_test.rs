//! End-to-end integration tests for Jest config dependency propagation.
//!
//! Exercises the full pipeline (fact extraction -> base graph -> reducer pipeline ->
//! affected set computation) to verify that Jest config files, their file refs
//! (globalSetup, transform, setupFiles, preset), and test file matching work
//! correctly through the config star topology.
//!
//! Each scenario uses an in-memory VFS with fixture files, builds the graph via
//! [`FactsPipelineBuilder`], and then computes [`AffectedSet`] to verify
//! propagation behaviour.
//!
//! # Note on testMatch patterns
//!
//! These tests use explicit `testMatch: ["**/*.test.ts"]` in configs rather than
//! relying on Jest's defaults (`**/?(*.)+(spec|test).[jt]s?(x)`). The default
//! patterns use extended glob syntax (`?(...)`, `+(...)`, `[jt]`) that the
//! reducer's lightweight glob matcher does not yet support. Using simple globs
//! exercises the full pipeline without depending on extended glob support.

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

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Builds an import graph from fixture files using the full pipeline.
///
/// Uses `PluginRegistry::with_defaults()` to obtain both the fact collector
/// registry and plugin reducers (including `JestConfigReducer`). Returns the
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

// ─── Scenario 1: globalSetup change affects all tests ───────────────────────

/// Verifies that changing a `globalSetup` file propagates to all test files
/// governed by that config, regardless of whether they directly import it.
///
/// The graph topology is:
///   jest.config.ts -> setup.ts (globalSetup)
///   a.test.ts -> jest.config.ts (via testMatch)
///   b.test.ts -> jest.config.ts (via testMatch)
///   a.test.ts -> a.ts (direct import)
///
/// Changing `setup.ts` should affect both test files because config depends on
/// setup and both tests depend on config.
#[test]
fn global_setup_change_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  globalSetup: "./setup.ts",
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file("/project/setup.ts", "export default async function() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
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
        "a.test.ts should be affected when globalSetup changes"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected when globalSetup changes"
    );
}

// ─── Scenario 2: Config file change affects all tests ───────────────────────

/// Verifies that changing the jest.config.ts file itself propagates to all
/// test files. The config is the hub of the star topology -- every test depends
/// on it, so a config change affects everything.
#[test]
fn config_change_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  globalSetup: "./setup.ts",
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file("/project/setup.ts", "export default async function() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
        "/project/setup.ts".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/a.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "jest.config.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected when config changes"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected when config changes"
    );
}

// ─── Scenario 3: Source change only affects importing test ──────────────────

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
        "/project/jest.config.ts",
        r#"
export default {
  globalSetup: "./setup.ts",
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file("/project/setup.ts", "export default async function() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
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

// ─── Scenario 4: Transitive dep of globalSetup affects all tests ────────────

/// Verifies that a change to a transitive dependency of globalSetup propagates
/// through the full chain: db-seed.ts -> setup.ts -> jest.config.ts -> test files.
///
/// This tests that the graph correctly models the transitive closure through
/// Jest config infrastructure files.
#[test]
fn transitive_dep_of_global_setup_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  globalSetup: "./setup.ts",
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file(
        "/project/setup.ts",
        "import { seed } from './db-seed';\nexport default async function() { seed(); }",
    );
    fs.add_file(
        "/project/db-seed.ts",
        "export function seed() { /* seed db */ }",
    );
    fs.add_file("/project/src/a.test.ts", "test('a', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
        "/project/setup.ts".into(),
        "/project/db-seed.ts".into(),
        "/project/src/a.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "db-seed.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "setup.ts"),
        "setup.ts should be affected (it imports db-seed.ts)"
    );
    assert!(
        is_affected(&affected, &interner, "jest.config.ts"),
        "jest.config.ts should be affected (it references setup.ts as globalSetup)"
    );
    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected (via db-seed -> setup -> config -> test)"
    );
}

// ─── Scenario 5: jest.config.json works ─────────────────────────────────────

/// Verifies that JSON-format Jest configs (`jest.config.json`) are correctly
/// parsed and wired into the graph, with setupFiles creating edges that
/// propagate affected status to test files.
#[test]
fn jest_config_json_works() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.json",
        r#"{
  "setupFiles": ["./polyfills.ts"],
  "testMatch": ["**/*.test.ts"]
}"#,
    );
    fs.add_file("/project/polyfills.ts", "// polyfills");
    fs.add_file("/project/src/app.test.ts", "test('app', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.json".into(),
        "/project/polyfills.ts".into(),
        "/project/src/app.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "polyfills.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/app.test.ts"),
        "app.test.ts should be affected when polyfills.ts changes (via setupFiles in JSON config)"
    );
}

// ─── Scenario 6: Monorepo closest-config ────────────────────────────────────

/// Verifies the closest-config assignment in a monorepo layout.
///
/// Test files should be linked to the jest config closest to them in the
/// directory tree. A change to `packages/foo/setup.ts` should only affect
/// tests governed by `packages/foo/jest.config.ts`, not tests governed by
/// the root config.
#[test]
fn monorepo_closest_config() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file(
        "/project/packages/foo/jest.config.ts",
        r#"
export default {
  globalSetup: "./setup.ts",
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file(
        "/project/packages/foo/setup.ts",
        "export default async function() {}",
    );
    fs.add_file(
        "/project/packages/foo/src/foo.test.ts",
        "test('foo', () => {});",
    );
    fs.add_file("/project/src/root.test.ts", "test('root', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
        "/project/packages/foo/jest.config.ts".into(),
        "/project/packages/foo/setup.ts".into(),
        "/project/packages/foo/src/foo.test.ts".into(),
        "/project/src/root.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "packages/foo/setup.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "packages/foo/src/foo.test.ts"),
        "foo.test.ts should be affected (governed by packages/foo/jest.config.ts)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/root.test.ts"),
        "root.test.ts should NOT be affected (governed by root config, not foo config)"
    );
}

// ─── Scenario 7: testMatch filtering ────────────────────────────────────────

/// Verifies that testMatch filtering controls which test files are linked to a
/// config. When testMatch is `["**/*.spec.ts"]`, only `.spec.ts` files get a
/// config edge -- `.test.ts` files do not and therefore are not affected by
/// config changes.
#[test]
fn test_match_filtering() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  testMatch: ["**/*.spec.ts"],
};
"#,
    );
    fs.add_file("/project/src/a.spec.ts", "test('a', () => {});");
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
        "/project/src/a.spec.ts".into(),
        "/project/src/b.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "jest.config.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/a.spec.ts"),
        "a.spec.ts should be affected (matches testMatch pattern)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should NOT be affected (does not match testMatch pattern '**/*.spec.ts')"
    );
}

// ─── Scenario 8: Transform external package edge ────────────────────────────

/// Verifies that external package references in transform config options
/// produce external edges in the graph. The config node should have an
/// external edge to `@swc/jest` (from the transform value) and to `jest`
/// (always added by the reducer).
#[test]
fn transform_external_package_edge() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/jest.config.ts",
        r#"
export default {
  transform: { "^.+\\.tsx?$": "@swc/jest" },
  testMatch: ["**/*.test.ts"],
};
"#,
    );
    fs.add_file("/project/src/a.test.ts", "test('a', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/jest.config.ts".into(),
        "/project/src/a.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);

    let config_id = file_id(&interner, "jest.config.ts");

    // Config should have an external edge to @swc/jest (from transform)
    let swc_importers = graph.files_importing_external("@swc/jest");
    assert!(
        swc_importers.contains(&config_id),
        "jest.config.ts should have an external edge to '@swc/jest' from the transform option"
    );

    // Config should always have an external edge to jest
    let jest_importers = graph.files_importing_external("jest");
    assert!(
        jest_importers.contains(&config_id),
        "jest.config.ts should always have an external edge to 'jest'"
    );
}
