//! Tests for FactsPipelineBuilder — the convenience constructor.

use std::path::Path;

use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput, StampedResolutions};
use soll_graph::reducer::cache::ReducerCache;

#[test]
fn facts_pipeline_empty_files_produces_empty_graph() {
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &[],
        root: Path::new("/p"),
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
    assert_eq!(result.graph.node_count(), 0);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn facts_pipeline_single_file_creates_one_node() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    let topology = WorkspaceTopology::empty();

    let files = vec!["/p/src/a.ts".into()];
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    assert_eq!(result.graph.node_count(), 1);
}

#[test]
fn facts_pipeline_resolves_relative_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");
    let topology = WorkspaceTopology::empty();

    let files = vec!["/p/src/a.ts".into(), "/p/src/b.ts".into()];
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    assert_eq!(result.graph.node_count(), 2);
    assert!(result.graph.edge_count() > 0, "should have resolved edges");
}

#[test]
fn facts_pipeline_handles_external_packages_without_panic() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.ts", "import React from 'react';");
    let topology = WorkspaceTopology::empty();

    // The pipeline should not panic when encountering external packages.
    // External imports are tracked via add_file_to_external_edge.
    let files = vec!["/p/src/app.ts".into()];
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    assert_eq!(result.graph.node_count(), 1);
}

#[test]
fn facts_pipeline_is_default() {
    let _builder = FactsPipelineBuilder::default();
}

/// Verifies that build returns timing data with non-negative values.
///
/// This is the baseline: even for a trivially small graph the timing breakdown
/// must be structurally sound (facts_ms + base_graph_ms are present; reducer
/// names match the builtin names).
#[test]
fn facts_pipeline_build_returns_timing() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");
    let topology = WorkspaceTopology::empty();

    let files = vec!["/p/src/a.ts".into(), "/p/src/b.ts".into()];
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    let (_result, timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());

    // Timing values are u64, so can't be negative.
    // Just verify the structure is correct.
    let spec_names: Vec<&str> = timing
        .pipeline
        .specifier_reducers
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert!(
        spec_names.contains(&"ExtensionProbe"),
        "ExtensionProbe must be in specifier_reducers"
    );
    assert!(
        spec_names.contains(&"Workspace"),
        "Workspace must be in specifier_reducers"
    );

    let enrich_names: Vec<&str> = timing
        .pipeline
        .enrichment_reducers
        .iter()
        .map(|(n, _)| n.as_str())
        .collect();
    assert!(
        enrich_names.contains(&"BarrelClassifier"),
        "BarrelClassifier must be in enrichment_reducers"
    );
}

fn edge_targets_of_b(
    fs: &MemoryFs,
    entries: Vec<soll_store::types::ResolutionCacheEntry>,
    stamp: Option<[u8; 8]>,
) -> ([u8; 8], Vec<String>) {
    let topology = WorkspaceTopology::empty();
    let files = vec![
        "/p/src/a.ts".into(),
        "/p/src/b.ts".into(),
        "/p/src/c.ts".into(),
    ];
    let input = PipelineInput {
        files: &files,
        root: Path::new("/p"),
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
    let (result, timing) = FactsPipelineBuilder::new()
        .with_pre_resolved(StampedResolutions { stamp, entries })
        .build(&input, &mut ReducerCache::new());
    let targets = result
        .graph
        .edge_arena()
        .iter()
        .filter(|e| e.from.resolve(&result.interner) == "src/b.ts")
        .map(|e| e.to.resolve(&result.interner).to_owned())
        .collect();
    (timing.resolution_stamp, targets)
}

#[test]
fn pre_resolved_entries_are_used_only_under_a_matching_stamp() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");
    fs.add_file("/p/src/c.ts", "export const a = 2;");
    let poisoned = vec![soll_store::types::ResolutionCacheEntry {
        key: "src\0./a".to_owned(),
        resolution: soll_store::types::CachedResolution {
            resolved_path: "src/c.ts".to_owned(),
            reducer_name: "ExtensionProbe".to_owned(),
            is_external: false,
            external_package: String::new(),
            scope: soll_store::types::CachedCacheScope::FileLocal,
        },
    }];

    let (stamp, fresh) = edge_targets_of_b(&fs, Vec::new(), None);
    assert_eq!(fresh, vec!["src/a.ts"]);

    let (_, with_stamp) = edge_targets_of_b(&fs, poisoned.clone(), Some(stamp));
    assert_eq!(
        with_stamp,
        vec!["src/c.ts"],
        "matching stamp reuses entries"
    );

    let (_, other_stamp) = edge_targets_of_b(&fs, poisoned.clone(), Some([0xAA; 8]));
    assert_eq!(
        other_stamp,
        vec!["src/a.ts"],
        "other stamp discards entries"
    );

    let (_, no_stamp) = edge_targets_of_b(&fs, poisoned, None);
    assert_eq!(no_stamp, vec!["src/a.ts"], "missing stamp discards entries");
}
