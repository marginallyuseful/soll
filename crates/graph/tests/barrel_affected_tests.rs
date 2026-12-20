//! Tests for symbol-aware affected-set propagation through barrel files.
//!
//! These tests verify that `AffectedSet::compute` correctly filters affected
//! files when propagating through barrel nodes — only consumers that import
//! a changed symbol are affected, not all consumers of the barrel.

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, Interner, SymbolId};
use soll_graph::affected::AffectedSet;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_graph::SelectionTask;

/// Helper: intern a path and create a FileNode with configurable barrel status.
fn add_node(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    path: &str,
    is_barrel: bool,
) -> FileId {
    let file_id = FileId::new(interner.intern(path));
    let mut annotations = Annotations::new();
    if is_barrel {
        annotations.set(
            &BARREL,
            &BarrelInfo {
                has_star_export: false,
            },
        );
    }
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        annotations,
    });
    file_id
}

/// Helper: intern a symbol name into a SymbolId.
fn sym(interner: &mut Interner, name: &str) -> SymbolId {
    SymbolId::new(interner.intern(name))
}

/// Helper: add a directed edge with specific symbols (import edge).
fn add_edge_with_symbols(
    graph: &mut ImportGraph,
    from: FileId,
    to: FileId,
    symbols: Vec<SymbolId>,
) {
    let symbol_flow = if symbols.is_empty() {
        None
    } else {
        Some(SymbolFlow::named(symbols))
    };
    graph.add_edge(FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow,
        raw_specifier: None,
    });
}

/// Helper: add a wildcard (empty symbols) edge — represents `export * from '...'`.
fn add_edge_wildcard(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
}

#[test]
fn barrel_affected_named_reexport_filters_consumers() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false);
    let other_ts = add_node(&mut graph, &mut interner, "other.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", true);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false);

    let foo = sym(&mut interner, "foo");
    let baz = sym(&mut interner, "baz");

    add_edge_with_symbols(&mut graph, barrel, impl_ts, vec![foo]);
    add_edge_with_symbols(&mut graph, barrel, other_ts, vec![baz]);
    add_edge_with_symbols(&mut graph, consumer_a, barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, barrel, vec![baz]);

    let affected = AffectedSet::compute(&[impl_ts], &graph, SelectionTask::default());

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(consumer_a),
        "consumer_a imports {{foo}} which traces to impl.ts"
    );
    assert!(
        !affected.is_affected(consumer_b),
        "consumer_b only imports {{baz}} from other.ts"
    );
}

#[test]
fn barrel_affected_star_export_propagates_all() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", true);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_wildcard(&mut graph, barrel, impl_ts);
    add_edge_with_symbols(&mut graph, consumer_a, barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph, SelectionTask::default());

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(consumer_a),
        "star export -> unconditional"
    );
    assert!(
        affected.is_affected(consumer_b),
        "star export -> unconditional"
    );
}

#[test]
fn barrel_affected_non_barrel_propagates_all() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_with_symbols(&mut graph, consumer_a, lib, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, lib, vec![bar]);

    let affected = AffectedSet::compute(&[lib], &graph, SelectionTask::default());

    assert!(affected.is_affected(lib));
    assert!(
        affected.is_affected(consumer_a),
        "non-barrel propagates unconditionally"
    );
    assert!(
        affected.is_affected(consumer_b),
        "non-barrel propagates unconditionally"
    );
}

#[test]
fn barrel_affected_nested_barrel_chain() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false);
    let inner_barrel = add_node(&mut graph, &mut interner, "inner/index.ts", true);
    let outer_barrel = add_node(&mut graph, &mut interner, "outer/index.ts", true);
    let consumer_foo = add_node(&mut graph, &mut interner, "consumer_foo.ts", false);
    let consumer_bar = add_node(&mut graph, &mut interner, "consumer_bar.ts", false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_with_symbols(&mut graph, inner_barrel, impl_ts, vec![foo]);
    add_edge_with_symbols(&mut graph, outer_barrel, inner_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_foo, outer_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_bar, outer_barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph, SelectionTask::default());

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(inner_barrel));
    assert!(affected.is_affected(outer_barrel));
    assert!(
        affected.is_affected(consumer_foo),
        "foo traces through both barrels to impl.ts"
    );
    assert!(
        !affected.is_affected(consumer_bar),
        "bar does not originate from impl.ts"
    );
}

#[test]
fn barrel_affected_nested_chain_star_collapses() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false);
    let inner_barrel = add_node(&mut graph, &mut interner, "inner/index.ts", true);
    let outer_barrel = add_node(&mut graph, &mut interner, "outer/index.ts", true);
    let consumer_foo = add_node(&mut graph, &mut interner, "consumer_foo.ts", false);
    let consumer_bar = add_node(&mut graph, &mut interner, "consumer_bar.ts", false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_wildcard(&mut graph, inner_barrel, impl_ts);
    add_edge_with_symbols(&mut graph, outer_barrel, inner_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_foo, outer_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_bar, outer_barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph, SelectionTask::default());

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(inner_barrel));
    assert!(affected.is_affected(outer_barrel));
    assert!(
        affected.is_affected(consumer_foo),
        "star at inner level -> unconditional"
    );
    assert!(
        affected.is_affected(consumer_bar),
        "star at inner level -> unconditional"
    );
}

#[test]
fn barrel_affected_multiple_sources() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let src_a = add_node(&mut graph, &mut interner, "src_a.ts", false);
    let src_b = add_node(&mut graph, &mut interner, "src_b.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", true);
    let consumer = add_node(&mut graph, &mut interner, "consumer.ts", false);

    let x = sym(&mut interner, "x");
    let y = sym(&mut interner, "y");

    add_edge_with_symbols(&mut graph, barrel, src_a, vec![x]);
    add_edge_with_symbols(&mut graph, barrel, src_b, vec![y]);
    add_edge_with_symbols(&mut graph, consumer, barrel, vec![x]);

    let affected_a = AffectedSet::compute(&[src_a], &graph, SelectionTask::default());
    assert!(affected_a.is_affected(src_a));
    assert!(affected_a.is_affected(barrel));
    assert!(
        affected_a.is_affected(consumer),
        "consumer imports {{x}} from src_a"
    );

    let affected_b = AffectedSet::compute(&[src_b], &graph, SelectionTask::default());
    assert!(affected_b.is_affected(src_b));
    assert!(affected_b.is_affected(barrel));
    assert!(
        !affected_b.is_affected(consumer),
        "consumer doesn't import {{y}}"
    );
}

#[test]
fn barrel_affected_renamed_reexport_propagates_to_consumers() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let use_sentry = add_node(&mut graph, &mut interner, "src/useSentry.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "src/index.ts", true);
    let test_file = add_node(
        &mut graph,
        &mut interner,
        "src/__tests__/useSentry.test.tsx",
        false,
    );

    let sym_use_sentry = sym(&mut interner, "useSentry");

    add_edge_with_symbols(&mut graph, barrel, use_sentry, vec![sym_use_sentry]);
    add_edge_with_symbols(&mut graph, test_file, barrel, vec![sym_use_sentry]);

    let affected = AffectedSet::compute(&[use_sentry], &graph, SelectionTask::default());

    assert!(affected.is_affected(use_sentry));
    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(test_file),
        "test imports useSentry through barrel — must be affected"
    );
}

#[test]
fn barrel_affected_seed_barrel_propagates_unconditionally() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let use_sentry = add_node(&mut graph, &mut interner, "src/useSentry.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "src/index.ts", true);
    let test_file = add_node(
        &mut graph,
        &mut interner,
        "src/__tests__/useSentry.test.tsx",
        false,
    );

    let sym_use_sentry = sym(&mut interner, "useSentry");

    add_edge_with_symbols(&mut graph, barrel, use_sentry, vec![sym_use_sentry]);
    add_edge_with_symbols(&mut graph, test_file, barrel, vec![sym_use_sentry]);

    let affected = AffectedSet::compute(&[barrel], &graph, SelectionTask::default());

    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(test_file),
        "barrel itself changed — all importers must be affected"
    );
    assert!(
        !affected.is_affected(use_sentry),
        "source file should not be affected when only the barrel changed"
    );
}

#[test]
fn barrel_affected_reprocesses_barrel_when_a_source_joins_late() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let c = add_node(&mut graph, &mut interner, "c.ts", false);
    let v = add_node(&mut graph, &mut interner, "v.ts", false);
    let w = add_node(&mut graph, &mut interner, "w.ts", false);
    let barrel = add_node(&mut graph, &mut interner, "barrel.ts", true);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false);

    let a = sym(&mut interner, "a");
    let b = sym(&mut interner, "b");

    add_edge_with_symbols(&mut graph, barrel, c, vec![a]);
    add_edge_with_symbols(&mut graph, v, c, vec![a]);
    add_edge_wildcard(&mut graph, w, v);
    add_edge_with_symbols(&mut graph, barrel, w, vec![b]);
    add_edge_with_symbols(&mut graph, consumer_a, barrel, vec![a]);
    add_edge_with_symbols(&mut graph, consumer_b, barrel, vec![b]);

    let affected = AffectedSet::compute(&[c], &graph, SelectionTask::default());

    assert!(affected.is_affected(consumer_a), "a is re-exported from c");
    assert!(
        affected.is_affected(consumer_b),
        "b is re-exported from w, which joins the set after the barrel was processed"
    );
}
