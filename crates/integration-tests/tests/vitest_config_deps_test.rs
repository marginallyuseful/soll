//! End-to-end integration tests for Vitest config dependency propagation.
//!
//! Exercises the full pipeline (fact extraction -> base graph -> reducer pipeline ->
//! affected set computation) to verify that Vitest config files, their file refs
//! (setupFiles, globalSetup, environment), test file matching, workspace resolution,
//! in-source testing, vi.mock edge severing, per-file environment directives, and
//! alias resolution all work correctly through the config star topology.
//!
//! Each scenario uses an in-memory VFS with fixture files, builds the graph via
//! [`FactsPipelineBuilder`], and then computes [`AffectedSet`] to verify
//! propagation behaviour.

use std::path::{Path, PathBuf};

use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Builds an import graph from fixture files using the full pipeline.
///
/// Uses `FactCollectorRegistry::with_defaults()` so the `VitestConfigCollector`,
/// `VitestInSourceCollector`, and `VitestMockCollector` are active. Returns the
/// graph and interner for subsequent assertions.
fn build_graph(
    root: &Path,
    fs: &MemoryFs,
    files: &[PathBuf],
) -> (ImportGraph, soll_core::Interner) {
    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let registry = FactCollectorRegistry::new().with_defaults();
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
        .build(&input, &mut ReducerCache::new());
    (result.graph, result.interner)
}

/// Builds an import graph with a file_set provided for workspace glob expansion.
///
/// The `file_set` parameter enables the workspace reducer to expand project globs
/// against a known set of root-relative paths, which is required for the workspace
/// project resolution test scenario.
fn build_graph_with_file_set(
    root: &Path,
    fs: &MemoryFs,
    files: &[PathBuf],
    file_set: &rustc_hash::FxHashSet<String>,
) -> (ImportGraph, soll_core::Interner) {
    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
    let registry = FactCollectorRegistry::new().with_defaults();
    let input = PipelineInput {
        files,
        root,
        topology: &topology,
        vfs: fs,
        file_set: Some(file_set),
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_registry(registry)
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

// ─── Scenario 1: setupFiles change affects all tests ───────────────────────

/// Verifies that changing a `setupFiles` entry propagates to all test files
/// governed by that Vitest config.
///
/// The graph topology is:
///   vitest.config.ts -> setup.ts (setupFiles)
///   a.test.ts -> vitest.config.ts (via include match)
///   b.test.ts -> vitest.config.ts (via include match)
///
/// Changing `setup.ts` should affect both test files because config depends on
/// setup and both tests depend on config.
#[test]
fn setup_file_change_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    setupFiles: ['./setup.ts'],
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file("/project/setup.ts", "export function setup() {}");
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/setup.ts".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/a.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "setup.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected when setupFiles entry changes"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected when setupFiles entry changes"
    );
}

// ─── Scenario 2: Config file change affects all tests ──────────────────────

/// Verifies that changing the vitest.config.ts file itself propagates to all
/// test files. The config is the hub of the star topology -- every test depends
/// on it, so a config change affects everything.
#[test]
fn config_change_affects_all_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/src/a.test.ts",
        "import { a } from './a';\ntest('a', () => {});",
    );
    fs.add_file("/project/src/b.test.ts", "test('b', () => {});");
    fs.add_file("/project/src/a.ts", "export const a = 1;");

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/a.test.ts".into(),
        "/project/src/b.test.ts".into(),
        "/project/src/a.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "vitest.config.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "src/a.test.ts"),
        "a.test.ts should be affected when config changes"
    );
    assert!(
        is_affected(&affected, &interner, "src/b.test.ts"),
        "b.test.ts should be affected when config changes"
    );
}

// ─── Scenario 3: Source change only affects importing test ─────────────────

/// Verifies that changing a source file only affects tests that directly or
/// transitively import it -- not all tests in the project.
///
/// `utils.ts` is imported by `a.test.ts` but not by `b.test.ts`, so changing
/// `utils.ts` should only affect `a.test.ts`.
#[test]
fn source_change_only_affects_importing_test() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/src/utils.ts",
        "export function add(a: number, b: number) { return a + b; }",
    );
    fs.add_file(
        "/project/test/a.test.ts",
        "import { add } from '../src/utils';\ntest('add', () => { expect(add(1,2)).toBe(3); });",
    );
    fs.add_file(
        "/project/test/b.test.ts",
        "test('standalone', () => { expect(true).toBe(true); });",
    );

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/utils.ts".into(),
        "/project/test/a.test.ts".into(),
        "/project/test/b.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/utils.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/a.test.ts"),
        "a.test.ts should be affected (it imports utils.ts)"
    );
    assert!(
        !is_affected(&affected, &interner, "test/b.test.ts"),
        "b.test.ts should NOT be affected (it does not import utils.ts)"
    );
}

// ─── Scenario 4: Monorepo closest-config ──────────────────────────────────

/// Verifies the closest-config assignment in a monorepo layout.
///
/// Test files should be linked to the vitest config closest to them in the
/// directory tree. A change to `packages/foo/setup.ts` should only affect
/// tests governed by `packages/foo/vitest.config.ts`, not tests governed by
/// the root config.
#[test]
fn monorepo_closest_config() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/packages/foo/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    setupFiles: ['./setup.ts'],
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/packages/foo/setup.ts",
        "export function setupFoo() {}",
    );
    fs.add_file(
        "/project/packages/foo/src/foo.test.ts",
        "test('foo', () => {});",
    );
    fs.add_file("/project/src/root.test.ts", "test('root', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/packages/foo/vitest.config.ts".into(),
        "/project/packages/foo/setup.ts".into(),
        "/project/packages/foo/src/foo.test.ts".into(),
        "/project/src/root.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "packages/foo/setup.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "packages/foo/src/foo.test.ts"),
        "foo.test.ts should be affected (governed by packages/foo/vitest.config.ts)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/root.test.ts"),
        "root.test.ts should NOT be affected (governed by root config, not foo config)"
    );
}

// ─── Scenario 5: Workspace project resolution ─────────────────────────────

/// Verifies that a `vitest.workspace.ts` file creates edges to project configs
/// discovered by expanding project globs against the file set.
///
/// The workspace exports `['packages/*']`, and the file set contains a
/// `packages/ui/vitest.config.ts`. The workspace node should have an edge to
/// the project config, so changing the workspace file affects project tests.
#[test]
fn workspace_project_resolution() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.workspace.ts",
        r#"
export default ['packages/*'];
"#,
    );
    fs.add_file(
        "/project/packages/ui/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/packages/ui/src/Button.test.ts",
        "test('Button renders', () => {});",
    );

    let files: Vec<PathBuf> = vec![
        "/project/vitest.workspace.ts".into(),
        "/project/packages/ui/vitest.config.ts".into(),
        "/project/packages/ui/src/Button.test.ts".into(),
    ];

    // Build a file_set so workspace glob expansion can find the project config.
    let file_set: rustc_hash::FxHashSet<String> = files
        .iter()
        .map(|p| {
            p.strip_prefix("/project")
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect();

    let (graph, interner) = build_graph_with_file_set(root, &fs, &files, &file_set);

    // The workspace node should have an edge to the project config.
    let ws_id = file_id(&interner, "vitest.workspace.ts");
    let config_id = file_id(&interner, "packages/ui/vitest.config.ts");

    let ws_edges: Vec<_> = graph.imports(ws_id).collect();
    let has_project_edge = ws_edges.iter().any(|e| e.to == config_id);
    assert!(
        has_project_edge,
        "vitest.workspace.ts should have an edge to packages/ui/vitest.config.ts"
    );
}

// ─── Scenario 6: In-source test detection ─────────────────────────────────

/// Verifies that a source file using `import.meta.vitest` is treated as a
/// test file when the config's `includeSource` glob matches it.
///
/// The config declares `includeSource: ['src/**/*.ts']`. A source file
/// containing `import.meta.vitest` usage matches this glob and should receive
/// a test -> config edge, making it affected when the config changes.
#[test]
fn in_source_test_detection() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
    includeSource: ['src/**/*.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/src/math.ts",
        r#"
export function add(a: number, b: number) {
  return a + b;
}

if (import.meta.vitest) {
  const { it, expect } = import.meta.vitest;
  it('adds', () => {
    expect(add(1, 2)).toBe(3);
  });
}
"#,
    );
    fs.add_file("/project/src/plain.ts", "export const value = 42;");

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/math.ts".into(),
        "/project/src/plain.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "vitest.config.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "src/math.ts"),
        "math.ts should be affected by config change (in-source test via import.meta.vitest)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/plain.ts"),
        "plain.ts should NOT be affected (no import.meta.vitest, no test pattern match)"
    );
}

// ─── Scenario 7: vi.mock severs edge ──────────────────────────────────────

/// Verifies that `vi.mock('./dep')` removes the dependency edge from the test
/// file to the mocked module.
///
/// When a test file calls `vi.mock('./dep')`, the VitestMockCollector emits
/// an `ImportAction::Remove` for that specifier, severing the static import
/// edge. As a result, changing `dep.ts` should NOT affect the test file.
#[test]
fn vi_mock_severs_edge() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/src/dep.ts",
        "export function fetchData() { return 'real'; }",
    );
    fs.add_file(
        "/project/src/app.test.ts",
        r#"
import { fetchData } from './dep';
import { vi, test, expect } from 'vitest';

vi.mock('./dep');

test('uses mocked dep', () => {
  expect(fetchData()).toBeUndefined();
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/dep.ts".into(),
        "/project/src/app.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/dep.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        !is_affected(&affected, &interner, "src/app.test.ts"),
        "app.test.ts should NOT be affected (vi.mock severs the dep.ts edge)"
    );
}

// ─── Scenario 8: Per-file environment directive ───────────────────────────

/// Verifies that a `@vitest-environment` comment directive in a test file
/// creates an external edge to the corresponding environment package.
///
/// When a test file contains `// @vitest-environment jsdom`, the
/// VitestInSourceCollector extracts the environment name and the
/// VitestConfigReducer maps it to the `jsdom` external package.
#[test]
fn per_file_environment_directive() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['**/*.test.ts'],
  },
});
"#,
    );
    fs.add_file(
        "/project/src/dom.test.ts",
        r#"
// @vitest-environment jsdom
import { test, expect } from 'vitest';

test('DOM test', () => {
  const el = document.createElement('div');
  expect(el).toBeDefined();
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/dom.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);

    let test_id = file_id(&interner, "src/dom.test.ts");

    // The test file should have an external edge to jsdom.
    let jsdom_importers = graph.files_importing_external("jsdom");
    assert!(
        jsdom_importers.contains(&test_id),
        "dom.test.ts should have an external edge to 'jsdom' from @vitest-environment directive"
    );
}

// ─── Scenario 9: Alias resolution ─────────────────────────────────────────

/// Verifies that `resolve.alias` entries in the Vitest config are extracted and
/// written as `vitest_aliases` annotations on graph nodes after the full pipeline.
///
/// The config defines `resolve.alias: { '@app': 'src' }`. After the pipeline
/// completes, test files governed by the config should carry a `vitest_aliases`
/// annotation containing the alias map, and non-test source files in scope
/// should also carry the resolve-only alias map.
///
/// This tests the VitestConfigReducer's alias annotation step (step 7). Full
/// end-to-end alias-based specifier resolution requires the VitestAliasReducer
/// to run after the VitestConfigReducer writes annotations, which is verified
/// separately in crates/graph/tests/vitest_alias_reducer_tests.rs.
#[test]
fn alias_resolution() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/vitest.config.ts",
        r#"
export default {
  resolve: {
    alias: {
      '@app': 'src',
    },
  },
  test: {
    include: ['**/*.test.ts'],
  },
};
"#,
    );
    fs.add_file(
        "/project/src/utils.ts",
        "export function greet(name: string) { return `Hello, ${name}`; }",
    );
    fs.add_file(
        "/project/test/greet.test.ts",
        r#"
import { greet } from '@app/utils';
import { test, expect } from 'vitest';

test('greets correctly', () => {
  expect(greet('World')).toBe('Hello, World');
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/src/utils.ts".into(),
        "/project/test/greet.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);

    // After the pipeline, test files should have vitest_aliases annotations.
    let test_id = file_id(&interner, "test/greet.test.ts");
    let test_node = graph.node(test_id).expect("test node must exist");
    let test_aliases: Option<soll_resolver::alias::AliasMap> =
        test_node.annotations.get("vitest_aliases");
    assert!(
        test_aliases.is_some(),
        "test file should have vitest_aliases annotation after pipeline"
    );

    let alias_map = test_aliases.unwrap();
    assert_eq!(
        alias_map.entries.len(),
        1,
        "alias map should have one entry for @app"
    );
    assert_eq!(alias_map.entries[0].find, "@app");
    assert_eq!(alias_map.entries[0].replacement, "src");

    // Non-test source files in scope should also have resolve-only aliases.
    let utils_id = file_id(&interner, "src/utils.ts");
    let utils_node = graph.node(utils_id).expect("utils node must exist");
    let utils_aliases: Option<soll_resolver::alias::AliasMap> =
        utils_node.annotations.get("vitest_aliases");
    assert!(
        utils_aliases.is_some(),
        "source file in config scope should have vitest_aliases annotation"
    );
}
