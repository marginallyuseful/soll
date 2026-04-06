//! Tests verifying the migration from direct is_barrel/symbols fields
//! to Annotations-based storage on FileNode and FileEdge.

mod annotation_migration {
    use filescope_core::annotations::Annotations;
    use filescope_core::path::RootRelativePath;
    use filescope_core::symbol_flow::{SymbolFlow, SYMBOL_FLOW_KEY};
    use filescope_core::{FileId, Interner, SymbolId};
    use filescope_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL_KEY};
    use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

    #[test]
    fn file_node_has_annotations_field() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/a.ts"));
        let node = FileNode {
            file_id,
            path: RootRelativePath::new("src/a.ts"),
            annotations: Annotations::new(),
        };
        assert!(node.annotations.is_empty());
    }

    #[test]
    fn file_node_barrel_via_annotation() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/index.ts"));
        let mut annotations = Annotations::new();
        annotations.set(
            BARREL_KEY,
            &BarrelInfo {
                has_star_export: false,
            },
        );
        let node = FileNode {
            file_id,
            path: RootRelativePath::new("src/index.ts"),
            annotations,
        };
        assert!(node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some());
    }

    #[test]
    fn file_node_no_barrel_by_default() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/lib.ts"));
        let node = FileNode {
            file_id,
            path: RootRelativePath::new("src/lib.ts"),
            annotations: Annotations::new(),
        };
        assert!(node.annotations.get::<BarrelInfo>(BARREL_KEY).is_none());
    }

    #[test]
    fn file_edge_has_annotations_field() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/a.ts"));
        let to = FileId::new(interner.intern("src/b.ts"));
        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            annotations: Annotations::new(),
        };
        assert!(edge.annotations.is_empty());
    }

    #[test]
    fn file_edge_symbol_flow_via_annotation() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/a.ts"));
        let to = FileId::new(interner.intern("src/b.ts"));
        let sym = SymbolId::new(interner.intern("foo"));

        let mut annotations = Annotations::new();
        annotations.set(SYMBOL_FLOW_KEY, &SymbolFlow::named(vec![sym]));

        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            annotations,
        };

        let flow: SymbolFlow = edge
            .annotations
            .get(SYMBOL_FLOW_KEY)
            .expect("edge should have symbol flow");
        assert_eq!(flow.names.len(), 1);
        assert_eq!(flow.names[0], sym);
    }

    #[test]
    fn file_edge_wildcard_symbol_flow() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/barrel.ts"));
        let to = FileId::new(interner.intern("src/impl.ts"));

        let mut annotations = Annotations::new();
        annotations.set(SYMBOL_FLOW_KEY, &SymbolFlow::wildcard());

        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            annotations,
        };

        let flow: SymbolFlow = edge.annotations.get(SYMBOL_FLOW_KEY).unwrap();
        assert!(flow.is_wildcard);
    }

    #[test]
    fn file_edge_file_level_symbol_flow() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/app.ts"));
        let to = FileId::new(interner.intern("src/styles.css"));

        let mut annotations = Annotations::new();
        annotations.set(SYMBOL_FLOW_KEY, &SymbolFlow::file_level());

        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::SideEffect,
            is_type_only: false,
            annotations,
        };

        let flow: SymbolFlow = edge.annotations.get(SYMBOL_FLOW_KEY).unwrap();
        assert!(flow.is_file_level());
    }

    #[test]
    fn barrel_info_round_trips_through_annotations() {
        let info = BarrelInfo {
            has_star_export: true,
        };
        let mut annotations = Annotations::new();
        annotations.set(BARREL_KEY, &info);

        let retrieved: BarrelInfo = annotations.get(BARREL_KEY).unwrap();
        assert!(retrieved.has_star_export);
    }

    #[test]
    fn graph_node_mutation_sets_barrel_annotation() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/index.ts"));
        let mut graph = ImportGraph::new();
        graph.add_node(FileNode {
            file_id,
            path: RootRelativePath::new("src/index.ts"),
            annotations: Annotations::new(),
        });

        // Initially not a barrel
        let node = graph.node(file_id).unwrap();
        assert!(node.annotations.get::<BarrelInfo>(BARREL_KEY).is_none());

        // Mutate to set barrel annotation
        let node_mut = graph.node_mut(file_id).unwrap();
        node_mut.annotations.set(
            BARREL_KEY,
            &BarrelInfo {
                has_star_export: true,
            },
        );

        // Verify
        let node = graph.node(file_id).unwrap();
        let info: BarrelInfo = node.annotations.get(BARREL_KEY).unwrap();
        assert!(info.has_star_export);
    }
}
