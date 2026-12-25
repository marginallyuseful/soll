//! End-to-end integration tests for Vitest config dependency propagation.
//!
//! Exercises the full pipeline (fact extraction -> base graph -> reducer pipeline ->
//! affected set computation) to verify that Vitest config files, their file refs
//! (setupFiles, globalSetup, environment), test file matching, workspace resolution,
//! in-source testing, vi.mock edges, per-file environment directives, and
//! alias resolution all work correctly through the config star topology.
//!
//! Each scenario uses an in-memory VFS with fixture files, builds the graph via
//! [`FactsPipelineBuilder`], and then computes [`AffectedSet`] to verify
//! propagation behaviour.

use std::path::{Path, PathBuf};

use integration_tests::suite::plugin_pipeline_builder;
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::PipelineInput;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;
use soll_graph::SelectionTask;

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Builds an import graph from fixture files using the full pipeline.
///
/// Uses `plugin_pipeline_builder()` to obtain both the fact collector
/// registry and plugin reducers (including `VitestConfigReducer`). Returns the
/// graph and interner for subsequent assertions.
fn build_graph(
    root: &Path,
    fs: &MemoryFs,
    files: &[PathBuf],
) -> (ImportGraph, soll_core::Interner) {
    let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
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
    let (result, _timing) = plugin_pipeline_builder().build(&input, &mut ReducerCache::new());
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
    let (result, _timing) = plugin_pipeline_builder().build(&input, &mut ReducerCache::new());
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
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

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
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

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
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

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
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/math.ts"),
        "math.ts should be affected by config change (in-source test via import.meta.vitest)"
    );
    assert!(
        !is_affected(&affected, &interner, "src/plain.ts"),
        "plain.ts should NOT be affected (no import.meta.vitest, no test pattern match)"
    );
}

// ─── Scenario 7: vi.mock keeps edge ───────────────────────────────────────

/// Verifies that `vi.mock('./dep')` keeps the dependency edge from the test
/// file to the mocked module.
///
/// An automock reads the real module, and a factory replaces only the exports
/// that it lists. A change of `dep.ts` can change the test result, so the test
/// file must be affected.
#[test]
fn vi_mock_keeps_edge() {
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
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "src/app.test.ts"),
        "app.test.ts should be affected (vi.mock keeps the dep.ts edge)"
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

/// Verifies that `resolve.alias` entries in the Vitest config cause unresolved
/// alias-based imports to be resolved during graph reduction.
///
/// The config defines `resolve.alias: { '@app': 'src' }`. The test file imports
/// `@app/utils` which specifier resolution can't resolve (no SpecifierReducer
/// handles it). VitestConfigReducer resolves the alias during graph reduction,
/// replacing the unresolved edge with a resolved edge to `src/utils.ts`.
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

    // File set is needed for alias resolution's extension probing.
    let file_set: rustc_hash::FxHashSet<String> =
        ["vitest.config.ts", "src/utils.ts", "test/greet.test.ts"]
            .iter()
            .map(|s| s.to_string())
            .collect();

    let (graph, interner) = build_graph_with_file_set(root, &fs, &files, &file_set);

    // The alias @app/utils should resolve to src/utils.ts.
    let test_id = file_id(&interner, "test/greet.test.ts");
    let utils_id = file_id(&interner, "src/utils.ts");

    let test_imports: Vec<_> = graph.imports(test_id).collect();
    let has_utils_edge = test_imports
        .iter()
        .any(|e| e.to == utils_id && e.kind == soll_graph::types::EdgeKind::Resolved);
    assert!(
        has_utils_edge,
        "alias @app/utils should be resolved to src/utils.ts by VitestConfigReducer"
    );
}

fn sources_affected_by_config_change(config_source: &str, sources: &[&str]) -> Vec<String> {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/vitest.config.ts", config_source);
    let mut files: Vec<PathBuf> = vec!["/project/vitest.config.ts".into()];
    for source in sources {
        let absolute = format!("/project/{source}");
        fs.add_file(&absolute, "export const value = 1;");
        files.push(absolute.into());
    }

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "vitest.config.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    sources
        .iter()
        .filter(|source| is_affected(&affected, &interner, source))
        .map(|source| source.to_string())
        .collect()
}

#[test]
fn config_without_include_links_tsx_and_cts_tests() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    globals: true,
  },
});
"#,
        &[
            "app/Button.test.tsx",
            "app/format.test.cts",
            "app/format.test.ts",
            "scene/Scene.spec.jsx",
            "scene/loader.spec.mts",
            "app/format.ts",
            "app/Button.tsx",
        ],
    );

    assert_eq!(
        affected,
        vec![
            "app/Button.test.tsx",
            "app/format.test.cts",
            "app/format.test.ts",
            "scene/Scene.spec.jsx",
            "scene/loader.spec.mts",
        ]
    );
}

#[test]
fn config_without_exclude_skips_default_excluded_paths() {
    let affected = sources_affected_by_config_change(
        "export default { test: { globals: true } };",
        &[
            "app/format.test.ts",
            "dist/format.test.js",
            "cypress/e2e/format.test.ts",
            "build.config.test.ts",
            "vendor/node_modules/pkg/format.test.js",
            ".git/hooks/format.test.js",
        ],
    );

    assert_eq!(
        affected,
        vec![
            "app/format.test.ts",
            "dist/format.test.js",
            "cypress/e2e/format.test.ts",
            "build.config.test.ts",
        ]
    );
}

#[test]
fn projects_link_the_union_of_project_includes() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { test: { include: ['app/**/*.check.ts'] } },
      { test: { exclude: ['scene/skip/**'] } },
    ],
  },
});
"#,
        &[
            "app/format.check.ts",
            "app/Button.test.tsx",
            "scene/Scene.test.ts",
            "scene/skip/Hidden.test.ts",
            "scene/skip/Hidden.check.ts",
            "app/format.ts",
        ],
    );

    assert_eq!(
        affected,
        vec![
            "app/format.check.ts",
            "app/Button.test.tsx",
            "scene/Scene.test.ts",
        ]
    );
}

#[test]
fn config_with_explicit_include_keeps_that_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['app/**/*.test.ts'],
  },
});
"#,
        &[
            "app/format.test.ts",
            "app/Button.test.tsx",
            "scene/Scene.test.ts",
        ],
    );

    assert_eq!(affected, vec!["app/format.test.ts"]);
}

#[test]
fn unreadable_project_entries_fall_back_to_the_default_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
import { sharedProjects, makeProject } from './projects';
export default defineConfig({
  test: {
    projects: [
      'packages/*',
      ...sharedProjects,
      makeProject('scene'),
      { test: { include: ['app/**/*.check.ts'] } },
    ],
  },
});
"#,
        &[
            "app/format.check.ts",
            "app/Button.test.tsx",
            "scene/Scene.spec.cts",
            "app/format.ts",
        ],
    );

    assert_eq!(
        affected,
        vec![
            "app/format.check.ts",
            "app/Button.test.tsx",
            "scene/Scene.spec.cts",
        ]
    );
}

#[test]
fn define_project_entries_apply_their_own_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig, defineProject } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      defineProject({ test: { include: ['app/**/*.check.ts'] } }),
    ],
  },
});
"#,
        &["app/format.check.ts", "app/format.test.ts"],
    );

    assert_eq!(affected, vec!["app/format.check.ts"]);
}

#[test]
fn project_setup_file_change_affects_project_tests() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/vitest.config.ts",
        r#"
export default {
  test: {
    projects: [
      { test: { setupFiles: ['./scene/setup.ts'], include: ['scene/**/*.test.tsx'] } },
    ],
  },
};
"#,
    );
    fs.add_file("/project/scene/setup.ts", "export const setup = 1;");
    fs.add_file("/project/scene/Scene.test.tsx", "test('scene', () => {});");

    let files: Vec<PathBuf> = vec![
        "/project/vitest.config.ts".into(),
        "/project/scene/setup.ts".into(),
        "/project/scene/Scene.test.tsx".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "scene/setup.ts")];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::default());

    assert!(
        is_affected(&affected, &interner, "scene/Scene.test.tsx"),
        "a project setupFiles change should affect the tests of that project"
    );
}

#[test]
fn project_extending_the_root_inherits_the_root_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['src/**/*.check.ts'],
    projects: [{ extends: true, test: { name: 'node' } }],
  },
});
"#,
        &["src/a.check.ts", "src/a.test.ts"],
    );

    assert_eq!(affected, vec!["src/a.check.ts"]);
}

#[test]
fn project_without_extends_uses_the_default_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['src/**/*.check.ts'],
    projects: [{ test: { name: 'node' } }],
  },
});
"#,
        &["src/a.check.ts", "src/a.test.ts"],
    );

    assert_eq!(affected, vec!["src/a.test.ts"]);
}

#[test]
fn project_root_moves_the_project_include_under_that_directory() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { test: { root: './packages/ui', include: ['src/**/*.test.ts'] } },
    ],
  },
});
"#,
        &[
            "packages/ui/src/x.test.ts",
            "packages/ui/lib/y.test.ts",
            "packages/api/src/z.test.ts",
        ],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.test.ts"]);
}

#[test]
fn project_with_computed_root_keeps_the_root_include() {
    let affected = sources_affected_by_config_change(
        r#"
import { resolve } from 'node:path';
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['packages/**/*.test.ts'],
    projects: [
      { test: { root: resolve(__dirname, 'packages/ui'), include: ['src/**/*.test.ts'] } },
    ],
  },
});
"#,
        &["packages/ui/src/x.test.ts", "tools/y.test.ts"],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.test.ts"]);
}

#[test]
fn project_with_computed_root_links_tests_below_the_project_root() {
    let affected = sources_affected_by_config_change(
        r#"
import { resolve } from 'node:path';
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { test: { root: resolve(__dirname, 'packages/ui'), include: ['src/**/*.check.ts'] } },
    ],
  },
});
"#,
        &["packages/ui/src/x.check.ts"],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.check.ts"]);
}

#[test]
fn project_with_computed_root_and_dot_slash_include_links_tests_below_the_project_root() {
    let affected = sources_affected_by_config_change(
        r#"
import { resolve } from 'node:path';
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { test: { root: resolve(__dirname, 'packages/ui'), include: ['./src/**/*.check.ts'] } },
    ],
  },
});
"#,
        &["packages/ui/src/x.check.ts"],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.check.ts"]);
}

#[test]
fn project_with_computed_root_inheriting_the_root_include_links_tests_below_the_project_root() {
    let affected = sources_affected_by_config_change(
        r#"
import { resolve } from 'node:path';
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    include: ['src/**/*.check.ts'],
    projects: [
      { extends: true, test: { root: resolve(__dirname, 'packages/ui') } },
    ],
  },
});
"#,
        &["packages/ui/src/x.check.ts"],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.check.ts"]);
}

#[test]
fn project_include_outside_the_project_root_links_the_tests_it_names() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { test: { root: './packages/ui', include: ['../shared/src/**/*.check.ts'] } },
    ],
  },
});
"#,
        &["packages/shared/src/x.check.ts"],
    );

    assert_eq!(affected, vec!["packages/shared/src/x.check.ts"]);
}

#[test]
fn project_with_root_and_dir_links_tests_below_the_project_root() {
    let affected = sources_affected_by_config_change(
        r#"
import { defineConfig } from 'vitest/config';
export default defineConfig({
  test: {
    projects: [
      { root: './packages', test: { dir: 'ui', include: ['src/**/*.check.ts'] } },
    ],
  },
});
"#,
        &["packages/ui/src/x.check.ts"],
    );

    assert_eq!(affected, vec!["packages/ui/src/x.check.ts"]);
}

#[test]
fn nested_optional_groups_in_include_match_every_variant() {
    let affected = sources_affected_by_config_change(
        r#"
export default {
  test: {
    include: ['src/x?(a|?(b)).test.ts'],
  },
};
"#,
        &[
            "src/x.test.ts",
            "src/xa.test.ts",
            "src/xb.test.ts",
            "src/xc.test.ts",
        ],
    );

    assert_eq!(
        affected,
        vec!["src/x.test.ts", "src/xa.test.ts", "src/xb.test.ts"]
    );
}

const STORYBOOK_CONFIG: &str = r#"
import { defineConfig } from 'vitest/config';
import { storybookTest } from '@storybook/addon-vitest/vitest-plugin';

export default defineConfig({
  test: {
    projects: [
      {
        plugins: [storybookTest({ configDir: '.storybook' })],
        test: { name: 'storybook', browser: { enabled: true } },
      },
    ],
  },
});
"#;

const PLAIN_CONFIG: &str = r#"
import { defineConfig } from 'vitest/config';

export default defineConfig({
  test: { projects: [{ test: { name: 'unit' } }] },
});
"#;

fn storybook_fixture(config: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![
        ("vitest.config.ts", config),
        (
            ".storybook/preview.ts",
            "import '../src/global.css';\nimport { setup } from '../src/setup';\nsetup();\nexport default {};",
        ),
        ("src/global.css", "body { margin: 0; }"),
        ("src/setup.ts", "export function setup() {}"),
        ("src/unrelated.ts", "export const unrelated = 1;"),
        (
            "src/Button.stories.tsx",
            "import { Button } from './Button';\nexport default { component: Button };\nexport const Primary = {};",
        ),
        (
            "src/Button.browser.test.tsx",
            "import { Button } from './Button';\ntest('button', () => {});",
        ),
        ("src/Button.tsx", "export function Button() { return null; }"),
    ]
}

fn tests_selected_for_change(fixture: &[(&str, &str)], changed: &str) -> Vec<String> {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for (path, source) in fixture {
        let absolute = format!("/project/{path}");
        fs.add_file(&absolute, source);
        files.push(absolute.into());
    }

    let file_set: rustc_hash::FxHashSet<String> =
        fixture.iter().map(|(path, _)| (*path).to_owned()).collect();
    let (graph, interner) = build_graph_with_file_set(root, &fs, &files, &file_set);
    let changed = vec![file_id(&interner, changed)];
    let affected = AffectedSet::compute(&changed, &graph, SelectionTask::Test);

    ["src/Button.stories.tsx", "src/Button.browser.test.tsx"]
        .into_iter()
        .filter(|path| is_affected(&affected, &interner, path))
        .map(str::to_owned)
        .collect()
}

const STORYBOOK_TESTS: [&str; 2] = ["src/Button.stories.tsx", "src/Button.browser.test.tsx"];

#[test]
fn storybook_preview_css_import_selects_story_tests() {
    let selected =
        tests_selected_for_change(&storybook_fixture(STORYBOOK_CONFIG), "src/global.css");

    assert_eq!(selected, STORYBOOK_TESTS);
}

#[test]
fn storybook_preview_module_import_selects_story_tests() {
    let selected = tests_selected_for_change(&storybook_fixture(STORYBOOK_CONFIG), "src/setup.ts");

    assert_eq!(selected, STORYBOOK_TESTS);
}

#[test]
fn storybook_preview_change_selects_story_tests() {
    let selected = tests_selected_for_change(
        &storybook_fixture(STORYBOOK_CONFIG),
        ".storybook/preview.ts",
    );

    assert_eq!(selected, STORYBOOK_TESTS);
}

#[test]
fn module_outside_the_preview_graph_still_selects_no_story_test() {
    let selected =
        tests_selected_for_change(&storybook_fixture(STORYBOOK_CONFIG), "src/unrelated.ts");

    assert!(selected.is_empty(), "selected: {selected:?}");
}

#[test]
fn preview_change_selects_no_test_without_the_storybook_plugin() {
    let selected =
        tests_selected_for_change(&storybook_fixture(PLAIN_CONFIG), ".storybook/preview.ts");

    assert!(selected.is_empty(), "selected: {selected:?}");
}
