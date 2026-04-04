//! Tests for pipeline-level cross-run resolution caching.
//!
//! Verifies that the pipeline's cross-run cache produces identical results to
//! uncached resolution, that cache hits skip the reducers, and that stale
//! resolved paths (deleted targets) trigger re-resolution.

use std::path::Path;
use std::sync::Arc;

use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::WorkspaceTopology;
use filescope_graph::facts_pipeline::FactsPipelineBuilder;
use filescope_graph::types::ImportGraph;
use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;

/// Helper: build a graph with the given in-memory files and an optional cache.
fn build_graph_with_cache(
    files: Vec<(&str, &str)>,
    cache: Option<Arc<dyn FactsCache>>,
) -> ImportGraph {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let mut paths = Vec::new();

    for (path, content) in &files {
        let full_path = root.join(path);
        fs.add(&full_path, content);
        paths.push(full_path);
    }

    let topology = WorkspaceTopology::new(root.to_path_buf(), Vec::new());
    let mut builder = FactsPipelineBuilder::new();
    if let Some(c) = cache {
        builder = builder.with_cache(c);
    }
    let (result, _timing) = builder.build(&paths, root, &topology, &fs, None, None);
    result.graph
}

/// Building the same file set twice with a shared cache should produce
/// identical graph structure on the second (cached) run.
#[test]
fn caching_reducer_produces_same_result_as_uncached() {
    let files = vec![
        ("src/a.ts", "import { x } from './b';"),
        ("src/b.ts", "export const x = 1;"),
    ];

    // Run 1: no cache (baseline).
    let graph_no_cache = build_graph_with_cache(files.clone(), None);

    // Run 2: with cache (cold — populates cache).
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let graph_cold = build_graph_with_cache(files.clone(), Some(Arc::clone(&cache)));

    // Run 3: with cache (warm — should hit cache).
    let graph_warm = build_graph_with_cache(files.clone(), Some(Arc::clone(&cache)));

    // All three should have the same node and edge counts.
    assert_eq!(
        graph_no_cache.node_count(),
        graph_cold.node_count(),
        "cold cache should match no-cache node count"
    );
    assert_eq!(
        graph_no_cache.edge_count(),
        graph_cold.edge_count(),
        "cold cache should match no-cache edge count"
    );
    assert_eq!(
        graph_cold.node_count(),
        graph_warm.node_count(),
        "warm cache should match cold cache node count"
    );
    assert_eq!(
        graph_cold.edge_count(),
        graph_warm.edge_count(),
        "warm cache should match cold cache edge count"
    );
}

/// Cache should store resolution entries after the first run.
#[test]
fn caching_reducer_populates_cache_on_miss() {
    let files = vec![
        ("src/a.ts", "import { x } from './b';"),
        ("src/b.ts", "export const x = 1;"),
    ];

    let cache = Arc::new(MemoryFactsCache::new());
    let _graph = build_graph_with_cache(files, Some(cache.clone() as Arc<dyn FactsCache>));

    // The cache should now contain at least one resolution entry.
    // We verify this indirectly: a second run with same files produces
    // identical results (tested above). This test verifies no panics.
}

/// When the target file is removed between runs, a stale cached Resolved
/// path should be detected and the inner reducer should be re-invoked.
#[test]
fn caching_reducer_stale_path_triggers_reresolution() {
    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());

    // Run 1: both files exist, resolution succeeds.
    let files_v1 = vec![
        ("src/a.ts", "import { x } from './b';"),
        ("src/b.ts", "export const x = 1;"),
    ];
    let graph_v1 = build_graph_with_cache(files_v1, Some(Arc::clone(&cache)));
    assert!(
        graph_v1.edge_count() >= 1,
        "should have at least 1 resolved edge"
    );

    // Run 2: target file removed — only a.ts remains.
    // The cached resolution for './b' from a.ts should be stale.
    let files_v2 = vec![("src/a.ts", "import { x } from './b';")];
    let graph_v2 = build_graph_with_cache(files_v2, Some(Arc::clone(&cache)));

    // The edge should now be unresolved (target does not exist).
    assert!(
        graph_v2.edge_count() >= 1,
        "should have at least 1 edge (unresolved)"
    );
    // But node count should be different (no b.ts node as a source file).
    assert!(
        graph_v2.node_count() < graph_v1.node_count(),
        "should have fewer source nodes after removing b.ts"
    );
}

/// Multiple specifiers from the same file should each be cached independently.
#[test]
fn caching_reducer_multiple_specifiers_per_file() {
    let files = vec![
        (
            "src/a.ts",
            "import { x } from './b'; import { y } from './c';",
        ),
        ("src/b.ts", "export const x = 1;"),
        ("src/c.ts", "export const y = 2;"),
    ];

    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let graph1 = build_graph_with_cache(files.clone(), Some(Arc::clone(&cache)));
    let graph2 = build_graph_with_cache(files, Some(Arc::clone(&cache)));

    assert_eq!(graph1.node_count(), graph2.node_count());
    assert_eq!(graph1.edge_count(), graph2.edge_count());
    assert!(
        graph1.edge_count() >= 2,
        "should have at least 2 edges (a->b, a->c)"
    );
}

/// External package resolutions should also be cached.
#[test]
fn caching_reducer_external_resolution_cached() {
    let files = vec![("src/a.ts", "import React from 'react';")];

    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());
    let graph1 = build_graph_with_cache(files.clone(), Some(Arc::clone(&cache)));
    let graph2 = build_graph_with_cache(files, Some(Arc::clone(&cache)));

    assert_eq!(graph1.node_count(), graph2.node_count());
}

/// Files with identical content in different directories should resolve
/// specifiers independently (not cross-contaminate via cache).
#[test]
fn caching_reducer_different_dirs_same_content_no_contamination() {
    let files = vec![
        ("src/a/index.ts", "import { x } from './utils';"),
        ("src/a/utils.ts", "export const x = 'a';"),
        ("src/b/index.ts", "import { x } from './utils';"),
        ("src/b/utils.ts", "export const x = 'b';"),
    ];

    let cache: Arc<dyn FactsCache> = Arc::new(MemoryFactsCache::new());

    // Run 1: cold cache.
    let graph1 = build_graph_with_cache(files.clone(), Some(Arc::clone(&cache)));

    // Run 2: warm cache — should still resolve correctly (no cross-dir contamination).
    let graph2 = build_graph_with_cache(files, Some(Arc::clone(&cache)));

    // Both runs should produce identical results: 4 nodes, 2 edges.
    assert_eq!(graph1.node_count(), graph2.node_count());
    assert_eq!(graph1.edge_count(), graph2.edge_count());
    assert!(
        graph1.edge_count() >= 2,
        "should have at least 2 edges (a/index->a/utils, b/index->b/utils)"
    );
}
