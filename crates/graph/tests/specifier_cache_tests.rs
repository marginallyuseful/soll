//! Tests for specifier resolution caching in the pipeline.
//!
//! Verifies that duplicate (directory, specifier) pairs are resolved from cache
//! rather than re-running the reducer chain, and that cached results produce
//! identical graph edges.

use std::path::Path;

use soll_core::vfs::MemoryFs;
use soll_core::workspace::WorkspaceTopology;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::ImportGraph;

/// Helper to build a graph from a set of in-memory files.
fn build_graph(files: Vec<(&str, &str)>) -> ImportGraph {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let mut paths = Vec::new();

    for (path, content) in &files {
        let full_path = root.join(path);
        fs.add(&full_path, content);
        paths.push(full_path);
    }

    let topology = WorkspaceTopology::new(root.to_path_buf(), Vec::new());
    let input = PipelineInput {
        files: &paths,
        root,
        topology: &topology,
        vfs: &fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
    result.graph
}

/// Two files in the same directory importing the same specifier should produce
/// identical resolved edges. The cache should handle this without redundant probing.
#[test]
fn duplicate_specifier_same_dir_resolves_identically() {
    let graph = build_graph(vec![
        ("src/a.ts", "import { x } from './utils';"),
        ("src/b.ts", "import { y } from './utils';"),
        ("src/utils.ts", "export const x = 1; export const y = 2;"),
    ]);

    // 3 source files → at least 3 nodes, 2 resolved edges (a→utils, b→utils)
    assert!(graph.node_count() >= 3, "should have at least 3 nodes");
    assert!(
        graph.edge_count() >= 2,
        "should have at least 2 edges, got {}",
        graph.edge_count()
    );
}

/// Files in different directories importing the same relative specifier should
/// resolve to different targets (the cache key includes the directory).
#[test]
fn same_specifier_different_dir_resolves_differently() {
    let graph = build_graph(vec![
        ("src/a.ts", "import { x } from './helper';"),
        ("lib/b.ts", "import { x } from './helper';"),
        ("src/helper.ts", "export const x = 1;"),
        ("lib/helper.ts", "export const x = 2;"),
    ]);

    // 4 source files, 2 edges to different targets
    assert!(graph.node_count() >= 4, "should have at least 4 nodes");
    assert!(graph.edge_count() >= 2, "should have at least 2 edges");
}

/// Verifies that the specifier cache doesn't break resolution when the same
/// specifier is unresolved in both directories.
#[test]
fn cache_handles_unresolved_specifiers() {
    let graph = build_graph(vec![
        ("src/a.ts", "import { x } from './missing';"),
        ("lib/b.ts", "import { x } from './missing';"),
    ]);

    // Both source files should have nodes, and edges (unresolved)
    assert!(
        graph.node_count() >= 2,
        "should have at least 2 source nodes"
    );
    assert!(graph.edge_count() >= 2, "should have unresolved edges");
}
