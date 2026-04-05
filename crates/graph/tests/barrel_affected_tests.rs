//! Tests for symbol-aware affected-set propagation through barrel files.
//!
//! These tests verify that `AffectedSet::compute` correctly filters affected
//! files when propagating through barrel nodes — only consumers that import
//! a changed symbol are affected, not all consumers of the barrel.

use filescope_core::path::RootRelativePath;
use filescope_core::{FileId, Interner, SymbolId};
use filescope_graph::affected::AffectedSet;
use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// Helper: intern a path and create a FileNode with configurable is_barrel.
fn add_node(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    path: &str,
    is_test: bool,
    is_barrel: bool,
) -> FileId {
    let file_id = FileId::new(interner.intern(path));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        is_test_file: is_test,
        is_barrel,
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
    graph.add_edge(FileEdge {
        from,
        to,
        symbols,
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
}

/// Helper: add a wildcard (empty symbols) edge.
fn add_edge_wildcard(graph: &mut ImportGraph, from: FileId, to: FileId) {
    add_edge_with_symbols(graph, from, to, vec![]);
}

#[test]
fn barrel_affected_named_reexport_filters_consumers() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false, false);
    let other_ts = add_node(&mut graph, &mut interner, "other.ts", false, false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", false, true);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false, false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false, false);

    let foo = sym(&mut interner, "foo");
    let baz = sym(&mut interner, "baz");

    add_edge_with_symbols(&mut graph, barrel, impl_ts, vec![foo]);
    add_edge_with_symbols(&mut graph, barrel, other_ts, vec![baz]);
    add_edge_with_symbols(&mut graph, consumer_a, barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, barrel, vec![baz]);

    let affected = AffectedSet::compute(&[impl_ts], &graph);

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

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false, false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", false, true);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false, false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false, false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_wildcard(&mut graph, barrel, impl_ts);
    add_edge_with_symbols(&mut graph, consumer_a, barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph);

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(consumer_a),
        "star export → unconditional"
    );
    assert!(
        affected.is_affected(consumer_b),
        "star export → unconditional"
    );
}

#[test]
fn barrel_affected_non_barrel_propagates_all() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false, false);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false, false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false, false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_with_symbols(&mut graph, consumer_a, lib, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_b, lib, vec![bar]);

    let affected = AffectedSet::compute(&[lib], &graph);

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

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false, false);
    let inner_barrel = add_node(&mut graph, &mut interner, "inner/index.ts", false, true);
    let outer_barrel = add_node(&mut graph, &mut interner, "outer/index.ts", false, true);
    let consumer_foo = add_node(&mut graph, &mut interner, "consumer_foo.ts", false, false);
    let consumer_bar = add_node(&mut graph, &mut interner, "consumer_bar.ts", false, false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_with_symbols(&mut graph, inner_barrel, impl_ts, vec![foo]);
    add_edge_with_symbols(&mut graph, outer_barrel, inner_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_foo, outer_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_bar, outer_barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph);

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

    let impl_ts = add_node(&mut graph, &mut interner, "impl.ts", false, false);
    let inner_barrel = add_node(&mut graph, &mut interner, "inner/index.ts", false, true);
    let outer_barrel = add_node(&mut graph, &mut interner, "outer/index.ts", false, true);
    let consumer_foo = add_node(&mut graph, &mut interner, "consumer_foo.ts", false, false);
    let consumer_bar = add_node(&mut graph, &mut interner, "consumer_bar.ts", false, false);

    let foo = sym(&mut interner, "foo");
    let bar = sym(&mut interner, "bar");

    add_edge_wildcard(&mut graph, inner_barrel, impl_ts);
    add_edge_with_symbols(&mut graph, outer_barrel, inner_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_foo, outer_barrel, vec![foo]);
    add_edge_with_symbols(&mut graph, consumer_bar, outer_barrel, vec![bar]);

    let affected = AffectedSet::compute(&[impl_ts], &graph);

    assert!(affected.is_affected(impl_ts));
    assert!(affected.is_affected(inner_barrel));
    assert!(affected.is_affected(outer_barrel));
    assert!(
        affected.is_affected(consumer_foo),
        "star at inner level → unconditional"
    );
    assert!(
        affected.is_affected(consumer_bar),
        "star at inner level → unconditional"
    );
}

#[test]
fn barrel_affected_multiple_sources() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let src_a = add_node(&mut graph, &mut interner, "src_a.ts", false, false);
    let src_b = add_node(&mut graph, &mut interner, "src_b.ts", false, false);
    let barrel = add_node(&mut graph, &mut interner, "barrel/index.ts", false, true);
    let consumer = add_node(&mut graph, &mut interner, "consumer.ts", false, false);

    let x = sym(&mut interner, "x");
    let y = sym(&mut interner, "y");

    add_edge_with_symbols(&mut graph, barrel, src_a, vec![x]);
    add_edge_with_symbols(&mut graph, barrel, src_b, vec![y]);
    add_edge_with_symbols(&mut graph, consumer, barrel, vec![x]);

    let affected_a = AffectedSet::compute(&[src_a], &graph);
    assert!(affected_a.is_affected(src_a));
    assert!(affected_a.is_affected(barrel));
    assert!(
        affected_a.is_affected(consumer),
        "consumer imports {{x}} from src_a"
    );

    let affected_b = AffectedSet::compute(&[src_b], &graph);
    assert!(affected_b.is_affected(src_b));
    assert!(affected_b.is_affected(barrel));
    assert!(
        !affected_b.is_affected(consumer),
        "consumer doesn't import {{y}}"
    );
}

#[test]
fn barrel_affected_renamed_reexport_propagates_to_consumers() {
    // Reproduces the bug: `export { default as useSentry } from './useSentry'`
    // The barrel→source edge carries the *exported* name so that importers
    // (who use the public name) match during symbol intersection.
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let use_sentry = add_node(&mut graph, &mut interner, "src/useSentry.ts", false, false);
    let barrel = add_node(&mut graph, &mut interner, "src/index.ts", false, true);
    let test_file = add_node(
        &mut graph,
        &mut interner,
        "src/__tests__/useSentry.test.tsx",
        true,
        false,
    );

    // Barrel re-exports: `export { default as useSentry } from './useSentry'`
    // Edge should carry the *exported* name "useSentry", not the source name "default".
    let sym_useSentry = sym(&mut interner, "useSentry");

    add_edge_with_symbols(&mut graph, barrel, use_sentry, vec![sym_useSentry]);

    // Test file: `import { useSentry } from '..'`
    add_edge_with_symbols(&mut graph, test_file, barrel, vec![sym_useSentry]);

    let affected = AffectedSet::compute(&[use_sentry], &graph);

    assert!(affected.is_affected(use_sentry));
    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(test_file),
        "test imports useSentry through barrel — must be affected"
    );
    assert!(
        affected.test_files().contains(&test_file),
        "test file must appear in test_files()"
    );
}

#[test]
fn barrel_affected_seed_barrel_propagates_unconditionally() {
    // When the barrel file itself is the changed file, all its importers
    // must be affected — the barrel's re-export structure may have changed.
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let use_sentry = add_node(&mut graph, &mut interner, "src/useSentry.ts", false, false);
    let barrel = add_node(&mut graph, &mut interner, "src/index.ts", false, true);
    let test_file = add_node(
        &mut graph,
        &mut interner,
        "src/__tests__/useSentry.test.tsx",
        true,
        false,
    );

    let sym_useSentry = sym(&mut interner, "useSentry");

    add_edge_with_symbols(&mut graph, barrel, use_sentry, vec![sym_useSentry]);
    add_edge_with_symbols(&mut graph, test_file, barrel, vec![sym_useSentry]);

    // Change the barrel itself.
    let affected = AffectedSet::compute(&[barrel], &graph);

    assert!(affected.is_affected(barrel));
    assert!(
        affected.is_affected(test_file),
        "barrel itself changed — all importers must be affected"
    );
    // The source file that the barrel re-exports from is NOT affected
    // (the change was to the barrel, not to the source).
    assert!(
        !affected.is_affected(use_sentry),
        "source file should not be affected when only the barrel changed"
    );
}
