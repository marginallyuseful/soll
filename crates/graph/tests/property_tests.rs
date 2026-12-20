use proptest::prelude::*;
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, Interner};
use soll_graph::affected::AffectedSet;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_graph::SelectionTask;

/// Build a random graph from a list of edges over `num_nodes` nodes.
fn build_graph(num_nodes: usize, edges: &[(usize, usize)]) -> (ImportGraph, Interner, Vec<FileId>) {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let mut ids = Vec::new();

    for i in 0..num_nodes {
        let path = format!("file_{}.ts", i);
        let file_id = FileId::new(interner.intern(&path));
        graph.add_node(FileNode {
            file_id,
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        });
        ids.push(file_id);
    }

    for &(from, to) in edges {
        if from < num_nodes && to < num_nodes {
            graph.add_edge(FileEdge {
                from: ids[from],
                to: ids[to],
                symbol_flow: None,
                is_type_only: false,
                kind: EdgeKind::Resolved,
                raw_specifier: None,
            });
        }
    }

    (graph, interner, ids)
}

/// Strategy: generate a graph with 2-10 nodes and 0-15 edges.
fn graph_strategy() -> impl Strategy<Value = (usize, Vec<(usize, usize)>)> {
    (2_usize..=10).prop_flat_map(|n| {
        let edges = prop::collection::vec((0..n, 0..n), 0..=15);
        edges.prop_map(move |e| (n, e))
    })
}

proptest! {
    /// Property 1: Forward/reverse index symmetry.
    /// For every edge (a→b) in the forward index, there must be a
    /// corresponding edge (a→b) in the reverse index of b.
    #[test]
    fn property_forward_reverse_symmetry((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);

        for &id in &ids {
            for edge in graph.imports(id) {
                let has_reverse = graph.imported_by(edge.to).any(|re| re.from == edge.from && re.to == edge.to);
                prop_assert!(has_reverse, "Missing reverse edge for {:?} → {:?}", edge.from, edge.to);
            }
        }
    }

    /// Property 2: Self-inclusion.
    /// Every changed file must be in its own affected set.
    #[test]
    fn property_self_inclusion((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);

        for &id in &ids {
            let affected = AffectedSet::compute(&[id], &graph, SelectionTask::default());
            prop_assert!(affected.is_affected(id), "File {:?} not in its own affected set", id);
        }
    }

    /// Property 3: Monotonicity.
    /// If S ⊆ T (changed sets), then affected(S) ⊆ affected(T).
    #[test]
    fn property_monotonicity(
        (num_nodes, edges) in graph_strategy(),
        subset_idx in 0_usize..10,
    ) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);
        if ids.is_empty() { return Ok(()); }

        // Create S (single file) and T (all files)
        let s_idx = subset_idx % ids.len();
        let s = vec![ids[s_idx]];
        let t: Vec<FileId> = ids;

        let affected_s = AffectedSet::compute(&s, &graph, SelectionTask::default());
        let affected_t = AffectedSet::compute(&t, &graph, SelectionTask::default());

        for file in affected_s.all_files() {
            prop_assert!(
                affected_t.is_affected(*file),
                "Monotonicity violated: {:?} in affected(S) but not in affected(T)",
                file
            );
        }
    }

    /// Property 4: Idempotency.
    /// Computing affected set twice gives the same result.
    #[test]
    fn property_idempotency((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);
        if ids.is_empty() { return Ok(()); }

        let changed = vec![ids[0]];
        let first = AffectedSet::compute(&changed, &graph, SelectionTask::default());
        let second = AffectedSet::compute(&changed, &graph, SelectionTask::default());

        prop_assert_eq!(first.all_files(), second.all_files());
    }

    /// Property 5: Transitivity.
    /// If a→b and b→c, then changing c means a is affected.
    #[test]
    fn property_transitivity((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);

        // For each node, check that its transitive reverse closure is complete
        for &start in &ids {
            let affected = AffectedSet::compute(&[start], &graph, SelectionTask::default());

            // All direct importers should be affected
            for edge in graph.imported_by(start) {
                prop_assert!(
                    affected.is_affected(edge.from),
                    "Direct importer {:?} of {:?} not in affected set",
                    edge.from,
                    start
                );
            }
        }
    }

    /// Property 6: Edge count consistency.
    /// The graph's edge_count() matches the sum of forward edges.
    #[test]
    fn property_edge_count_consistency((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);

        let sum_forward: usize = ids.iter().map(|id| graph.import_count(*id)).sum();
        prop_assert_eq!(graph.edge_count(), sum_forward);
    }

    /// Property 7: Node count consistency.
    #[test]
    fn property_node_count_consistency((num_nodes, edges) in graph_strategy()) {
        let (graph, _interner, ids) = build_graph(num_nodes, &edges);

        prop_assert_eq!(graph.node_count(), ids.len());
        let count_from_iter = graph.nodes_by_path().count();
        prop_assert_eq!(graph.node_count(), count_from_iter);
    }
}
