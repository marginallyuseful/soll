//! Tests for BarrelClassifierReducer — verifies barrel detection logic.
//!
//! A barrel file is one that contains at least one re-export (ReExportNamed,
//! ReExportWildcard, or ReExportNamespace). Files that mix local exports with
//! re-exports are also barrels. Files with only local exports or no exports
//! are not barrels.

use filescope_graph::base_build::BaseGraphBuilder;
use filescope_graph::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use filescope_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL_KEY};
use filescope_graph::reducer::cache::ReducerCache;
use filescope_graph::reducer::pipeline::Pipeline;
use filescope_graph::reducer::types::ReducerContext;
use std::path::Path;

use filescope_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use filescope_facts::collection::{collect_facts, CollectFactsContext};
use filescope_facts::custom::registry::FactCollectorRegistry;

/// Helper that runs the barrel classifier pipeline over a set of files in a MemoryFs.
fn run_barrel_classifier(fs: &MemoryFs, files: &[&str]) -> filescope_graph::types::ImportGraph {
    let paths: Vec<std::path::PathBuf> = files.iter().map(|p| p.into()).collect();
    let root = Path::new("/p");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();

    let ctx = CollectFactsContext {
        root,
        vfs: fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
    };
    let (facts, _profile, _timing) = collect_facts(&paths, &mut interner, &mut diag, &ctx, None);
    let mut graph = BaseGraphBuilder::build(&facts, root, &mut interner);

    let topology = WorkspaceTopology::empty();
    let pipeline = Pipeline::new().add_enrichment_reducer(BarrelClassifierReducer::new());
    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: fs,
        root,
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    pipeline.execute(&mut ctx, None);

    graph
}

#[test]
fn barrel_classifier_pure_reexport_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/index.ts",
        "export { a } from './a';\nexport * from './b';",
    );

    let graph = run_barrel_classifier(&fs, &["/p/src/index.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with only re-exports should be classified as barrel"
    );
}

#[test]
fn barrel_classifier_mixed_local_and_reexport_is_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/index.ts",
        "export { a } from './a';\nexport const b = 1;",
    );

    let graph = run_barrel_classifier(&fs, &["/p/src/index.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with at least one re-export should be classified as barrel"
    );
}

#[test]
fn barrel_classifier_only_local_exports_not_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let graph = run_barrel_classifier(&fs, &["/p/src/a.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        !node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with only local named exports should NOT be barrel"
    );
}

#[test]
fn barrel_classifier_empty_file_not_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/empty.ts", "");

    let graph = run_barrel_classifier(&fs, &["/p/src/empty.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        !node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with no exports should NOT be classified as barrel"
    );
}

#[test]
fn barrel_classifier_star_reexport_only_is_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/index.ts", "export * from './a';");

    let graph = run_barrel_classifier(&fs, &["/p/src/index.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with only star re-exports should be classified as barrel"
    );
}

#[test]
fn barrel_classifier_namespace_reexport_is_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/index.ts", "export * as A from './a';");

    let graph = run_barrel_classifier(&fs, &["/p/src/index.ts"]);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "file with only namespace re-exports should be classified as barrel"
    );
}
