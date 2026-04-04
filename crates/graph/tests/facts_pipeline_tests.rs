//! Tests for FactsPipelineBuilder — the convenience constructor.

use std::path::Path;

use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::facts_pipeline::FactsPipelineBuilder;

#[test]
fn facts_pipeline_empty_files_produces_empty_graph() {
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let (result, _timing) =
        FactsPipelineBuilder::new().build(&[], Path::new("/p"), &topology, &fs, None, None, None);
    assert_eq!(result.graph.node_count(), 0);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn facts_pipeline_single_file_creates_one_node() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    let topology = WorkspaceTopology::empty();

    let (result, _timing) = FactsPipelineBuilder::new().build(
        &["/p/src/a.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
        None,
        None,
        None,
    );
    assert_eq!(result.graph.node_count(), 1);
}

#[test]
fn facts_pipeline_resolves_relative_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");
    let topology = WorkspaceTopology::empty();

    let (result, _timing) = FactsPipelineBuilder::new().build(
        &["/p/src/a.ts".into(), "/p/src/b.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
        None,
        None,
        None,
    );
    assert_eq!(result.graph.node_count(), 2);
    assert!(result.graph.edge_count() > 0, "should have resolved edges");
}

#[test]
fn facts_pipeline_classifies_test_files() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.test.ts", "test('works', () => {});");
    let topology = WorkspaceTopology::empty();

    let (result, _timing) = FactsPipelineBuilder::new().build(
        &["/p/src/app.test.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
        None,
        None,
        None,
    );
    let node = result.graph.nodes().next().unwrap();
    assert!(node.is_test_file, "test file should be classified");
}

#[test]
fn facts_pipeline_handles_external_packages_without_panic() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.ts", "import React from 'react';");
    let topology = WorkspaceTopology::empty();

    // The pipeline should not panic when encountering external packages.
    // External imports are tracked via add_file_to_external_edge.
    let (result, _timing) = FactsPipelineBuilder::new().build(
        &["/p/src/app.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
        None,
        None,
        None,
    );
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

    let (_result, timing) = FactsPipelineBuilder::new().build(
        &["/p/src/a.ts".into(), "/p/src/b.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
        None,
        None,
        None,
    );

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
        enrich_names.contains(&"TestClassifier"),
        "TestClassifier must be in enrichment_reducers"
    );
    assert!(
        enrich_names.contains(&"ContentHash"),
        "ContentHash must be in enrichment_reducers"
    );
}
