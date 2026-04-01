//! Tests for FactsPipelineBuilder — the convenience constructor.

use std::path::Path;

use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::facts_pipeline::FactsPipelineBuilder;

#[test]
fn facts_pipeline_empty_files_produces_empty_graph() {
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let result = FactsPipelineBuilder::new().build(&[], Path::new("/p"), &topology, &fs);
    assert_eq!(result.graph.node_count(), 0);
    assert_eq!(result.graph.edge_count(), 0);
}

#[test]
fn facts_pipeline_single_file_creates_one_node() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    let topology = WorkspaceTopology::empty();

    let result =
        FactsPipelineBuilder::new().build(&["/p/src/a.ts".into()], Path::new("/p"), &topology, &fs);
    assert_eq!(result.graph.node_count(), 1);
}

#[test]
fn facts_pipeline_resolves_relative_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");
    let topology = WorkspaceTopology::empty();

    let result = FactsPipelineBuilder::new().build(
        &["/p/src/a.ts".into(), "/p/src/b.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
    );
    assert_eq!(result.graph.node_count(), 2);
    assert!(result.graph.edge_count() > 0, "should have resolved edges");
}

#[test]
fn facts_pipeline_classifies_test_files() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.test.ts", "test('works', () => {});");
    let topology = WorkspaceTopology::empty();

    let result = FactsPipelineBuilder::new().build(
        &["/p/src/app.test.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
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
    let result = FactsPipelineBuilder::new().build(
        &["/p/src/app.ts".into()],
        Path::new("/p"),
        &topology,
        &fs,
    );
    assert_eq!(result.graph.node_count(), 1);
}

#[test]
fn facts_pipeline_is_default() {
    let _builder = FactsPipelineBuilder::default();
}
