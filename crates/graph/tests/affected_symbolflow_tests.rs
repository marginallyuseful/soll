//! Tests verifying that affected-set computation reads SymbolFlow from edge
//! annotations rather than a direct symbols field.

mod affected_symbolflow {
    use filescope_core::annotations::Annotations;
    use filescope_core::path::RootRelativePath;
    use filescope_core::symbol_flow::{SymbolFlow, SYMBOL_FLOW_KEY};
    use filescope_core::{FileId, Interner, SymbolId};
    use filescope_graph::affected::AffectedSet;
    use filescope_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL_KEY};
    use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

    fn make_node(
        graph: &mut ImportGraph,
        interner: &mut Interner,
        path: &str,
        is_barrel: bool,
    ) -> FileId {
        let file_id = FileId::new(interner.intern(path));
        let mut annotations = Annotations::new();
        if is_barrel {
            annotations.set(
                BARREL_KEY,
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

    fn make_edge(
        graph: &mut ImportGraph,
        from: FileId,
        to: FileId,
        flow: SymbolFlow,
    ) {
        let mut annotations = Annotations::new();
        annotations.set(SYMBOL_FLOW_KEY, &flow);
        graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            annotations,
        });
    }

    fn sym(interner: &mut Interner, name: &str) -> SymbolId {
        SymbolId::new(interner.intern(name))
    }

    #[test]
    fn affected_reads_symbol_flow_named_from_annotations() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();

        let impl_ts = make_node(&mut graph, &mut interner, "impl.ts", false);
        let barrel = make_node(&mut graph, &mut interner, "barrel/index.ts", true);
        let consumer_a = make_node(&mut graph, &mut interner, "consumer_a.ts", false);
        let consumer_b = make_node(&mut graph, &mut interner, "consumer_b.ts", false);

        let foo = sym(&mut interner, "foo");
        let bar = sym(&mut interner, "bar");

        // Barrel re-exports foo from impl.ts
        make_edge(&mut graph, barrel, impl_ts, SymbolFlow::named(vec![foo]));
        // consumer_a imports foo from barrel
        make_edge(
            &mut graph,
            consumer_a,
            barrel,
            SymbolFlow::named(vec![foo]),
        );
        // consumer_b imports bar from barrel (not from impl.ts)
        make_edge(
            &mut graph,
            consumer_b,
            barrel,
            SymbolFlow::named(vec![bar]),
        );

        let affected = AffectedSet::compute(&[impl_ts], &graph);

        assert!(affected.is_affected(impl_ts));
        assert!(affected.is_affected(barrel));
        assert!(
            affected.is_affected(consumer_a),
            "consumer_a imports foo which traces to impl.ts via SymbolFlow annotation"
        );
        assert!(
            !affected.is_affected(consumer_b),
            "consumer_b only imports bar, not affected"
        );
    }

    #[test]
    fn affected_reads_symbol_flow_wildcard_from_annotations() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();

        let impl_ts = make_node(&mut graph, &mut interner, "impl.ts", false);
        let barrel = make_node(&mut graph, &mut interner, "barrel/index.ts", true);
        let consumer = make_node(&mut graph, &mut interner, "consumer.ts", false);

        let foo = sym(&mut interner, "foo");

        // Barrel wildcard-exports from impl.ts (export * from './impl')
        make_edge(&mut graph, barrel, impl_ts, SymbolFlow::file_level());
        // consumer imports foo from barrel
        make_edge(
            &mut graph,
            consumer,
            barrel,
            SymbolFlow::named(vec![foo]),
        );

        let affected = AffectedSet::compute(&[impl_ts], &graph);

        assert!(affected.is_affected(impl_ts));
        assert!(affected.is_affected(barrel));
        assert!(
            affected.is_affected(consumer),
            "wildcard/file-level export -> unconditional propagation via SymbolFlow"
        );
    }

    #[test]
    fn affected_uses_symbol_flow_overlaps_for_barrel_filtering() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();

        let impl_ts = make_node(&mut graph, &mut interner, "impl.ts", false);
        let other_ts = make_node(&mut graph, &mut interner, "other.ts", false);
        let barrel = make_node(&mut graph, &mut interner, "barrel/index.ts", true);
        let consumer = make_node(&mut graph, &mut interner, "consumer.ts", false);

        let foo = sym(&mut interner, "foo");
        let bar = sym(&mut interner, "bar");

        make_edge(&mut graph, barrel, impl_ts, SymbolFlow::named(vec![foo]));
        make_edge(&mut graph, barrel, other_ts, SymbolFlow::named(vec![bar]));
        make_edge(
            &mut graph,
            consumer,
            barrel,
            SymbolFlow::named(vec![bar]),
        );

        // Only other_ts changed -> consumer (importing bar) should be affected
        let affected = AffectedSet::compute(&[other_ts], &graph);

        assert!(affected.is_affected(other_ts));
        assert!(affected.is_affected(barrel));
        assert!(
            affected.is_affected(consumer),
            "consumer imports bar which traces to other_ts"
        );
    }

    #[test]
    fn affected_non_barrel_propagates_unconditionally_regardless_of_symbol_flow() {
        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();

        let lib = make_node(&mut graph, &mut interner, "lib.ts", false);
        let consumer = make_node(&mut graph, &mut interner, "consumer.ts", false);

        let foo = sym(&mut interner, "foo");

        make_edge(
            &mut graph,
            consumer,
            lib,
            SymbolFlow::named(vec![foo]),
        );

        let affected = AffectedSet::compute(&[lib], &graph);

        assert!(affected.is_affected(lib));
        assert!(
            affected.is_affected(consumer),
            "non-barrel -> unconditional propagation"
        );
    }
}
