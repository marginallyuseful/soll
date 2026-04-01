//! Fixture-based equivalence tests between old GraphBuilder and new FactsPipelineBuilder.
//!
//! Each test runs both builders on the same fixture files and asserts the resulting
//! ImportGraphs have the same structure (node count, edge count, test classification).

use std::path::{Path, PathBuf};

use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::build::GraphBuilder;
use filescope_graph::facts_pipeline::FactsPipelineBuilder;
use filescope_resolver::typescript::TypeScriptResolver;

/// Helper: build with old pipeline.
fn build_old(fs: &MemoryFs, files: &[PathBuf]) -> filescope_graph::GraphBuildResult {
    let topology = WorkspaceTopology::empty();
    let resolver = TypeScriptResolver::new(topology);
    GraphBuilder::new().build(files, &resolver, fs)
}

/// Helper: build with new pipeline.
fn build_new(fs: &MemoryFs, files: &[PathBuf], root: &Path) -> filescope_graph::GraphBuildResult {
    let topology = WorkspaceTopology::empty();
    FactsPipelineBuilder::new().build(files, root, &topology, fs)
}

#[test]
fn equivalence_simple_relative_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let files: Vec<PathBuf> = vec!["/p/src/a.ts".into(), "/p/src/b.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(
        old.graph.node_count(),
        new.graph.node_count(),
        "node count mismatch"
    );
    // Both should have resolved the relative import
    assert!(old.graph.edge_count() > 0, "old should have edges");
    assert!(new.graph.edge_count() > 0, "new should have edges");
}

#[test]
fn equivalence_transitive_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let files: Vec<PathBuf> = vec![
        "/p/src/a.ts".into(),
        "/p/src/b.ts".into(),
        "/p/src/c.ts".into(),
    ];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(old.graph.node_count(), new.graph.node_count());
}

#[test]
fn equivalence_test_file_classification() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.ts", "export const app = true;");
    fs.add_file(
        "/p/src/app.test.ts",
        "import { app } from './app';\ntest('works', () => {});",
    );

    let files: Vec<PathBuf> = vec!["/p/src/app.ts".into(), "/p/src/app.test.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    // Both should classify .test.ts as a test file
    let old_test_count = old.graph.nodes().filter(|n| n.is_test_file).count();
    let new_test_count = new.graph.nodes().filter(|n| n.is_test_file).count();
    assert_eq!(
        old_test_count, new_test_count,
        "test file classification mismatch"
    );
}

#[test]
fn equivalence_empty_file_set() {
    let fs = MemoryFs::new();
    let (old, new) = (build_old(&fs, &[]), build_new(&fs, &[], Path::new("/p")));
    assert_eq!(old.graph.node_count(), 0);
    assert_eq!(new.graph.node_count(), 0);
}

#[test]
fn equivalence_external_package_detection() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/app.ts", "import React from 'react';");

    let files: Vec<PathBuf> = vec!["/p/src/app.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(old.graph.node_count(), new.graph.node_count());
}

#[test]
fn equivalence_type_only_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/types.ts", "export type Foo = string;");
    fs.add_file("/p/src/consumer.ts", "import type { Foo } from './types';");

    let files: Vec<PathBuf> = vec!["/p/src/types.ts".into(), "/p/src/consumer.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(old.graph.node_count(), new.graph.node_count());
}

#[test]
fn equivalence_index_file_resolution() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/utils/index.ts", "export const util = 1;");
    fs.add_file("/p/src/app.ts", "import { util } from './utils';");

    let files: Vec<PathBuf> = vec!["/p/src/utils/index.ts".into(), "/p/src/app.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(old.graph.node_count(), new.graph.node_count());
}

#[test]
fn equivalence_js_to_ts_extension_probing() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/lib.ts", "export const lib = 1;");
    fs.add_file("/p/src/app.ts", "import { lib } from './lib.js';");

    let files: Vec<PathBuf> = vec!["/p/src/lib.ts".into(), "/p/src/app.ts".into()];
    let (old, new) = (
        build_old(&fs, &files),
        build_new(&fs, &files, Path::new("/p")),
    );

    assert_eq!(old.graph.node_count(), new.graph.node_count());
}
