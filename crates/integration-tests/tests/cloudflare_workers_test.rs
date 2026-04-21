//! End-to-end integration tests for Cloudflare Workers test selection.
//!
//! Exercises the full pipeline (fact extraction -> base graph -> reducer pipeline ->
//! affected set computation) to verify that Miniflare test files linked via
//! `@soll-wrangler-config` directives or build commands are correctly selected
//! when worker source files change, and not selected when unrelated files change.
//!
//! Also verifies `cloudflare:workers` specifier resolution to the wrangler config
//! `main` entry point, service binding traversal across multiple wrangler configs,
//! and `MiniflareNoConfig` diagnostic emission.
//!
//! Each scenario uses an in-memory VFS with fixture files, builds the graph via
//! [`FactsPipelineBuilder`], and then computes [`AffectedSet`] to verify
//! propagation behaviour.

use std::path::{Path, PathBuf};

use soll_core::{DiagnosticBag, ErrorCode, FileId, MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;
use soll_plugin::registry::PluginRegistry;

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Builds an import graph from fixture files using the full pipeline.
///
/// Uses `PluginRegistry::with_defaults()` to obtain both the fact collector
/// registry and plugin reducers (including `WranglerConfigReducer` and
/// `MiniflareWorkerRefReducer`). Returns the graph and interner for
/// subsequent assertions.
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
        .with_plugin_reducers(plugin_reducers)
        .build(&input, &mut ReducerCache::new());
    (result.graph, result.interner)
}

/// Builds an import graph and also returns diagnostics for assertions.
///
/// Same as [`build_graph`] but preserves the full [`GraphBuildResult`] so
/// callers can inspect `result.diagnostics` (e.g. to verify
/// `MiniflareNoConfig` emission).
fn build_graph_with_diagnostics(root: &Path, fs: &MemoryFs, files: &[PathBuf]) -> GraphBuildResult {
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
        .with_plugin_reducers(plugin_reducers)
        .build(&input, &mut ReducerCache::new());
    result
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

/// Returns `true` if any diagnostic in the bag has the given error code.
///
/// Used to verify that specific diagnostics are emitted (e.g.
/// `MiniflareNoConfig`) without asserting on the exact message text.
fn has_diagnostic(diagnostics: &DiagnosticBag, code: ErrorCode) -> bool {
    diagnostics.diagnostics().iter().any(|d| d.code == code)
}

// ─── Scenario 1: Miniflare test selected when worker source changes ───────

/// Verifies that a Miniflare test file is selected when a transitive
/// dependency of the worker source changes.
///
/// Setup:
///   - `wrangler.toml` declares `main = "src/index.ts"`
///   - `src/index.ts` imports `src/lib/db.ts`
///   - `test/worker.test.ts` has `@soll-wrangler-config wrangler.toml` +
///     `new Miniflare({...})`
///
/// Expected graph topology:
///   test/worker.test.ts -> wrangler.toml -> src/index.ts -> src/lib/db.ts
///
/// When `src/lib/db.ts` changes, the test file should be in the affected set
/// because the change propagates through the import chain.
#[test]
fn cloudflare_workers_miniflare_test_selected_when_worker_source_changes() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/wrangler.toml",
        "name = \"my-worker\"\nmain = \"src/index.ts\"\n",
    );
    fs.add_file(
        "/project/src/index.ts",
        "import { query } from './lib/db';\nexport default { fetch() { return query(); } };",
    );
    fs.add_file(
        "/project/src/lib/db.ts",
        "export function query() { return 'data'; }",
    );
    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
// @soll-wrangler-config ../wrangler.toml
import { Miniflare } from 'miniflare';

const mf = new Miniflare({
  script: '',
});

test('worker responds', async () => {
  const res = await mf.dispatchFetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/wrangler.toml".into(),
        "/project/src/index.ts".into(),
        "/project/src/lib/db.ts".into(),
        "/project/test/worker.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/lib/db.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/worker.test.ts"),
        "test file should be affected when a transitive worker source dependency changes"
    );
}

// ─── Scenario 2: Miniflare test NOT selected for unrelated change ──────────

/// Verifies that a Miniflare test file is NOT selected when an unrelated
/// file changes that is not part of the worker's import graph.
///
/// Setup: same as scenario 1, plus an `unrelated/other.ts` that is not
/// imported by any worker source file.
///
/// When `unrelated/other.ts` changes, the test file should NOT be affected.
#[test]
fn cloudflare_workers_miniflare_test_not_selected_for_unrelated_change() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/wrangler.toml",
        "name = \"my-worker\"\nmain = \"src/index.ts\"\n",
    );
    fs.add_file(
        "/project/src/index.ts",
        "import { query } from './lib/db';\nexport default { fetch() { return query(); } };",
    );
    fs.add_file(
        "/project/src/lib/db.ts",
        "export function query() { return 'data'; }",
    );
    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
// @soll-wrangler-config ../wrangler.toml
import { Miniflare } from 'miniflare';

const mf = new Miniflare({
  script: '',
});

test('worker responds', async () => {
  const res = await mf.dispatchFetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );
    fs.add_file(
        "/project/unrelated/other.ts",
        "export const unrelated = 42;",
    );

    let files: Vec<PathBuf> = vec![
        "/project/wrangler.toml".into(),
        "/project/src/index.ts".into(),
        "/project/src/lib/db.ts".into(),
        "/project/test/worker.test.ts".into(),
        "/project/unrelated/other.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "unrelated/other.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        !is_affected(&affected, &interner, "test/worker.test.ts"),
        "test file should NOT be affected when an unrelated file changes"
    );
}

// ─── Scenario 3: Wrangler config change selects test ───────────────────────

/// Verifies that changing the wrangler.toml itself selects the Miniflare
/// test file, since the test depends on the config.
///
/// The graph topology is:
///   test/worker.test.ts -> wrangler.toml -> src/index.ts
///
/// Changing `wrangler.toml` should affect the test file.
#[test]
fn cloudflare_workers_wrangler_config_change_selects_test() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/wrangler.toml",
        "name = \"my-worker\"\nmain = \"src/index.ts\"\n",
    );
    fs.add_file(
        "/project/src/index.ts",
        "export default { fetch() { return new Response('ok'); } };",
    );
    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
// @soll-wrangler-config ../wrangler.toml
import { Miniflare } from 'miniflare';

const mf = new Miniflare({
  script: '',
});

test('worker responds', async () => {
  const res = await mf.dispatchFetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/wrangler.toml".into(),
        "/project/src/index.ts".into(),
        "/project/test/worker.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "wrangler.toml")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/worker.test.ts"),
        "test file should be affected when wrangler.toml changes"
    );
}

// ─── Scenario 4: cloudflare:workers specifier resolves ─────────────────────

/// Verifies that `import { SELF } from "cloudflare:workers"` in a test file
/// creates an edge to the worker entry point declared in wrangler.toml.
///
/// Setup:
///   - `wrangler.toml` declares `main = "src/index.ts"`
///   - `test/worker.test.ts` imports from `"cloudflare:workers"`
///
/// The specifier reducer should resolve `cloudflare:workers` to `src/index.ts`,
/// so when `src/index.ts` changes the test file is in the affected set.
#[test]
fn cloudflare_workers_specifier_resolves() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/wrangler.toml",
        "name = \"my-worker\"\nmain = \"src/index.ts\"\n",
    );
    fs.add_file(
        "/project/src/index.ts",
        "export default { fetch() { return new Response('ok'); } };",
    );
    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
import { SELF } from "cloudflare:workers";

test('worker responds', async () => {
  const res = await SELF.fetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/wrangler.toml".into(),
        "/project/src/index.ts".into(),
        "/project/test/worker.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/index.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/worker.test.ts"),
        "test file should be affected when src/index.ts changes (via cloudflare:workers resolution)"
    );
}

// ─── Scenario 5: Service binding includes bound worker ─────────────────────

/// Verifies that service bindings in wrangler.toml create transitive
/// dependency edges so that changing a bound worker's source affects the
/// test file.
///
/// Setup:
///   - `api/wrangler.toml` (name = "api-worker", main = "api/src/index.ts",
///     services = [{binding: "AUTH", service: "auth-worker"}])
///   - `auth/wrangler.toml` (name = "auth-worker", main = "auth/src/index.ts")
///   - `test/api.test.ts` with `@soll-wrangler-config api/wrangler.toml`
///
/// Expected graph topology:
///   test/api.test.ts -> api/wrangler.toml -> api/src/index.ts
///   test/api.test.ts -> auth/wrangler.toml -> auth/src/index.ts (via service binding)
///
/// When `auth/src/index.ts` changes, the test IS in the affected set.
#[test]
fn cloudflare_workers_service_binding_includes_bound_worker() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/api/wrangler.toml",
        "name = \"api-worker\"\nmain = \"src/index.ts\"\n\n[[services]]\nbinding = \"AUTH\"\nservice = \"auth-worker\"\n",
    );
    fs.add_file(
        "/project/auth/wrangler.toml",
        "name = \"auth-worker\"\nmain = \"src/index.ts\"\n",
    );
    fs.add_file(
        "/project/api/src/index.ts",
        "export default { fetch(req, env) { return env.AUTH.fetch(req); } };",
    );
    fs.add_file(
        "/project/auth/src/index.ts",
        "export default { fetch() { return new Response('authenticated'); } };",
    );
    fs.add_file(
        "/project/test/api.test.ts",
        r#"
// @soll-wrangler-config ../api/wrangler.toml
import { Miniflare } from 'miniflare';

const mf = new Miniflare({
  script: '',
});

test('api calls auth', async () => {
  const res = await mf.dispatchFetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/api/wrangler.toml".into(),
        "/project/auth/wrangler.toml".into(),
        "/project/api/src/index.ts".into(),
        "/project/auth/src/index.ts".into(),
        "/project/test/api.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "auth/src/index.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/api.test.ts"),
        "test file should be affected when bound worker's source changes (via service binding)"
    );
}

// ─── Scenario 6: Direct import works natively ──────────────────────────────

/// Verifies that a test file using a direct import (no wrangler config or
/// Miniflare) is affected by the standard soll import graph when the
/// imported source changes.
///
/// This confirms that existing soll behaviour works without any Cloudflare
/// plugin intervention — the test file simply imports the worker source
/// directly.
#[test]
fn cloudflare_workers_direct_import_works_natively() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/src/index.ts",
        "export default { fetch() { return new Response('ok'); } };",
    );
    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
import worker from '../src/index';

test('worker has fetch', () => {
  expect(worker.fetch).toBeDefined();
});
"#,
    );

    let files: Vec<PathBuf> = vec![
        "/project/src/index.ts".into(),
        "/project/test/worker.test.ts".into(),
    ];

    let (graph, interner) = build_graph(root, &fs, &files);
    let changed = vec![file_id(&interner, "src/index.ts")];
    let affected = AffectedSet::compute(&changed, &graph);

    assert!(
        is_affected(&affected, &interner, "test/worker.test.ts"),
        "test file should be affected when directly imported source changes (standard soll behaviour)"
    );
}

// ─── Scenario 7: MiniflareNoConfig diagnostic ─────────────────────────────

/// Verifies that when a test file contains `new Miniflare({})` but has no
/// build command string and no `@soll-wrangler-config` directive, the
/// pipeline emits a `MiniflareNoConfig` diagnostic.
///
/// This is a guardrail that alerts users when Miniflare usage cannot be
/// linked to a wrangler config, meaning the test will not benefit from
/// change-based selection through the worker source graph.
#[test]
fn cloudflare_workers_miniflare_no_config_diagnostic() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();

    fs.add_file(
        "/project/test/worker.test.ts",
        r#"
import { Miniflare } from 'miniflare';

const mf = new Miniflare({});

test('worker responds', async () => {
  const res = await mf.dispatchFetch('http://localhost');
  expect(res.status).toBe(200);
});
"#,
    );

    let files: Vec<PathBuf> = vec!["/project/test/worker.test.ts".into()];

    let result = build_graph_with_diagnostics(root, &fs, &files);

    assert!(
        has_diagnostic(&result.diagnostics, ErrorCode::MiniflareNoConfig),
        "should emit MiniflareNoConfig diagnostic when Miniflare constructor has no config path"
    );
}
