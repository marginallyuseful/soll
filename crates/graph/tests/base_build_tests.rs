//! Tests for BaseGraphBuilder — verifies node creation from FactsMap.

use std::path::Path;

use filescope_core::{DiagnosticBag, FileId, Interner, MemoryFs};
use filescope_facts::collection::collect_facts;
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_facts::types::FactsMap;
use filescope_graph::base_build::BaseGraphBuilder;

#[test]
fn base_build_empty_facts_returns_empty_graph() {
    let facts = FactsMap::new();
    let mut interner = Interner::new();
    let graph = BaseGraphBuilder::build(&facts, Path::new("/project"), &mut interner);
    assert_eq!(graph.node_count(), 0);
    assert_eq!(graph.edge_count(), 0);
}

#[test]
fn base_build_one_fact_creates_one_node() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/index.ts", "export const x = 1;");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/index.ts".into()],
        Path::new("/project"),
        &mut interner,
        &fs,
        &mut diag,
        &registry,
        None,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, Path::new("/project"), &mut interner);
    assert_eq!(graph.node_count(), 1);
    assert_eq!(graph.edge_count(), 0);
}

#[test]
fn base_build_two_facts_creates_two_nodes_zero_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "export const a = 1;");
    fs.add_file("/project/src/b.ts", "import { a } from './a';");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/a.ts".into(), "/project/src/b.ts".into()],
        Path::new("/project"),
        &mut interner,
        &fs,
        &mut diag,
        &registry,
        None,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, Path::new("/project"), &mut interner);
    assert_eq!(graph.node_count(), 2);
    assert_eq!(graph.edge_count(), 0, "edges are deferred to reducers");
}

#[test]
fn base_build_node_has_correct_file_id() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/main.ts", "export const main = true;");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/main.ts".into()],
        Path::new("/project"),
        &mut interner,
        &fs,
        &mut diag,
        &registry,
        None,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, Path::new("/project"), &mut interner);
    let node = graph.nodes().next().expect("should have one node");
    // Verify the node's file_id matches what's in facts
    assert!(facts.get(node.file_id).is_some());
}

#[test]
fn base_build_is_test_file_defaults_to_false() {
    let mut fs = MemoryFs::new();
    // Even files with test-like names should have is_test_file=false here
    fs.add_file("/project/src/app.test.ts", "test('works', () => {});");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/app.test.ts".into()],
        Path::new("/project"),
        &mut interner,
        &fs,
        &mut diag,
        &registry,
        None,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, Path::new("/project"), &mut interner);
    let node = graph.nodes().next().expect("should have one node");
    assert!(
        !node.is_test_file,
        "is_test_file should be false; enrichment reducer sets it"
    );
}
