//! Tests for BaseGraphBuilder — verifies node creation from FactsMap.

use std::path::Path;

use soll_core::{DiagnosticBag, Interner, MemoryFs};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::types::FactsMap;
use soll_graph::base_build::BaseGraphBuilder;

#[test]
fn base_build_empty_facts_returns_empty_graph() {
    let facts = FactsMap::new();
    let mut interner = Interner::new();
    let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/project"), &mut interner);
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
    let ctx = CollectFactsContext {
        root: Path::new("/project"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/index.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/project"), &mut interner);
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
    let ctx = CollectFactsContext {
        root: Path::new("/project"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/a.ts".into(), "/project/src/b.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/project"), &mut interner);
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
    let ctx = CollectFactsContext {
        root: Path::new("/project"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/src/main.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );

    let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/project"), &mut interner);
    let node = graph.nodes_by_path().next().expect("should have one node");
    // Verify the node's file_id matches what's in facts
    assert!(facts.get(node.file_id).is_some());
}

#[test]
fn base_build_propagates_fact_annotations_to_graph_nodes() {
    let mut fs = MemoryFs::new();
    fs.add_file("/project/bunfig.toml", "[test]\npreload = []\n");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new().with_defaults();
    let ctx = CollectFactsContext {
        root: Path::new("/project"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/project/bunfig.toml".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );

    // Precondition: the fact has the "bun_config" annotation.
    let fact = facts.iter().next().expect("should have one fact");
    assert!(
        fact.1
            .annotations
            .has(&soll_facts::custom::bun_config::BUN_CONFIG),
        "BunConfigCollector should set 'bun_config' annotation on the fact"
    );

    let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/project"), &mut interner);
    let node = graph.nodes_by_path().next().expect("should have one node");

    // The graph node must carry the same annotation so consumers like
    // get_test_files() can find config nodes without accessing the FactsMap.
    assert!(
        node.annotations
            .has(&soll_facts::custom::bun_config::BUN_CONFIG),
        "fact annotations must propagate to graph node annotations"
    );
}
