//! End-to-end fixture tests for F-1: auto-detected lockfile/manifest changes
//! must propagate through the real import graph (not a hand-constructed
//! external edge) with no `--lockfile-*` flag.
//!
//! Complements `crates/cli/tests/f1_lockfile_deopt_tests.rs` (which spawns
//! the real `soll` binary against a git fixture) by exercising the pure
//! `soll_lockfile::manifest::resolve_manifest_changes` resolver against a graph
//! built the same way as the other integration-tests scenarios
//! (`FactsPipelineBuilder` + `MemoryFs`), so the external-edge resolution
//! (`import lodash from 'lodash'` -> `ExternalNode("lodash")`) is the real
//! resolver, not a manually constructed graph edge.
//!
//! See `docs/briefs/f1-lockfile-deopt.md`.

use std::path::{Path, PathBuf};

use soll_core::config::SollConfig;
use soll_core::{FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;
use soll_graph::SelectionTask;
use soll_plugin::registry::PluginRegistry;

/// Builds an import graph from fixture files using the full default pipeline
/// (fact collectors + plugin reducers), same as `bun_config_deps_test.rs`.
fn build_graph(root: &Path, fs: &MemoryFs, files: &[PathBuf]) -> (ImportGraph, Interner) {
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
fn file_id(interner: &Interner, rel_path: &str) -> FileId {
    let intern_id = interner.lookup(rel_path).unwrap_or_else(|| {
        panic!("path '{rel_path}' not found in interner -- was it included in the files list?")
    });
    FileId::new(intern_id)
}

#[test]
fn lockfile_bump_selects_importing_file_via_auto_detected_diff() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/src/a.ts",
        "import lodash from 'lodash';\nexport const a = lodash;\n",
    );

    let files: Vec<PathBuf> = vec!["/project/src/a.ts".into()];
    let (graph, interner) = build_graph(root, &fs, &files);

    let old_lock = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.20:\n    resolution: {integrity: sha512-old==}\n";
    let new_lock = "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-new==}\n";

    let changed = vec![PathBuf::from("pnpm-lock.yaml")];
    let read_base = |_: &Path| Some(old_lock.to_string());
    let read_current = |_: &Path| Some(new_lock.to_string());
    let resolution =
        soll_lockfile::manifest::resolve_manifest_changes(&changed, &read_base, &read_current);

    assert!(
        resolution.deopts.is_empty(),
        "a supported lockfile with both base and current content must diff precisely"
    );
    assert!(resolution.changed_packages.contains("lodash"));

    let affected = AffectedSet::compute_with_deps(
        &[],
        &resolution.changed_packages,
        &graph,
        SelectionTask::default(),
    );

    let a_id = file_id(&interner, "src/a.ts");
    assert!(
        affected.is_affected(a_id),
        "a.ts imports lodash, so it must be affected by the auto-detected lockfile bump"
    );
}

#[test]
fn package_json_edit_deopts_to_package_scope() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/packages/foo/index.ts", "export const foo = 1;\n");
    fs.add_file("/project/packages/bar/index.ts", "export const bar = 1;\n");

    let files: Vec<PathBuf> = vec![
        "/project/packages/foo/index.ts".into(),
        "/project/packages/bar/index.ts".into(),
    ];
    let (graph, interner) = build_graph(root, &fs, &files);

    let changed = vec![PathBuf::from("packages/foo/package.json")];
    let read_base = |_: &Path| Some("{}".to_string());
    let read_current = |_: &Path| Some(r#"{"main":"index.ts"}"#.to_string());
    let resolution =
        soll_lockfile::manifest::resolve_manifest_changes(&changed, &read_base, &read_current);

    assert_eq!(
        resolution.deopts.len(),
        1,
        "a package.json resolution-field edit deopts"
    );
    assert_eq!(
        resolution.deopts[0].scope,
        soll_lockfile::manifest::DeoptScope::Package("packages/foo".to_string())
    );

    // Apply deopts using the production code path.
    let mut affected = AffectedSet::compute_with_deps(
        &[],
        &resolution.changed_packages,
        &graph,
        SelectionTask::default(),
    );
    affected.apply_deopts(&graph, &resolution.deopts);

    let foo_id = file_id(&interner, "packages/foo/index.ts");
    let bar_id = file_id(&interner, "packages/bar/index.ts");
    assert!(
        affected.is_affected(foo_id),
        "package.json edit must cover its own package's files"
    );
    assert!(
        !affected.is_affected(bar_id),
        "a package-scoped deopt must not over-select an unrelated package"
    );
}

#[test]
fn package_json_edit_propagates_to_cross_package_importers() {
    let root = Path::new("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/packages/foo/index.ts", "export const foo = 1;\n");
    fs.add_file(
        "/project/packages/bar/consumer.ts",
        "import { foo } from '../foo/index';\nexport const useFoo = () => foo;\n",
    );

    let files: Vec<PathBuf> = vec![
        "/project/packages/foo/index.ts".into(),
        "/project/packages/bar/consumer.ts".into(),
    ];
    let (graph, interner) = build_graph(root, &fs, &files);

    let changed = vec![PathBuf::from("packages/foo/package.json")];
    let read_base = |_: &Path| Some("{}".to_string());
    let read_current = |_: &Path| Some(r#"{"main":"index.ts"}"#.to_string());
    let resolution =
        soll_lockfile::manifest::resolve_manifest_changes(&changed, &read_base, &read_current);

    assert_eq!(
        resolution.deopts.len(),
        1,
        "a package.json resolution-field edit deopts"
    );
    assert_eq!(
        resolution.deopts[0].scope,
        soll_lockfile::manifest::DeoptScope::Package("packages/foo".to_string())
    );

    // Apply deopts using the production code path.
    let mut affected = AffectedSet::compute_with_deps(
        &[],
        &resolution.changed_packages,
        &graph,
        SelectionTask::default(),
    );
    affected.apply_deopts(&graph, &resolution.deopts);

    let foo_id = file_id(&interner, "packages/foo/index.ts");
    let bar_id = file_id(&interner, "packages/bar/consumer.ts");
    assert!(
        affected.is_affected(foo_id),
        "package.json edit must cover its own package's files"
    );
    assert!(
        affected.is_affected(bar_id),
        "bar imports foo, so a package.json change in foo must propagate to bar (F-1 soundness)"
    );
}
