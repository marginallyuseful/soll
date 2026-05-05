//! Tests verifying the migration from direct is_barrel/symbols fields
//! to Annotations-based storage on FileNode and SymbolFlow on FileEdge.

mod annotation_migration {
    use soll_core::annotations::Annotations;
    use soll_core::path::RootRelativePath;
    use soll_core::symbol_flow::SymbolFlow;
    use soll_core::{FileId, Interner, SymbolId};
    use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};
    use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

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
            &BARREL,
            &BarrelInfo {
                has_star_export: false,
            },
        );
        let node = FileNode {
            file_id,
            path: RootRelativePath::new("src/index.ts"),
            annotations,
        };
        assert!(node.annotations.get(&BARREL).is_some());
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
        assert!(node.annotations.get(&BARREL).is_none());
    }

    #[test]
    fn file_edge_has_symbol_flow_field() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/a.ts"));
        let to = FileId::new(interner.intern("src/b.ts"));
        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        };
        assert!(edge.symbol_flow.is_none());
    }

    #[test]
    fn file_edge_symbol_flow_named() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/a.ts"));
        let to = FileId::new(interner.intern("src/b.ts"));
        let sym = SymbolId::new(interner.intern("foo"));

        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: Some(SymbolFlow::named(vec![sym])),
            raw_specifier: None,
        };

        let flow = edge
            .symbol_flow
            .as_ref()
            .expect("edge should have symbol flow");
        assert_eq!(flow.names.len(), 1);
        assert_eq!(flow.names[0], sym);
    }

    #[test]
    fn file_edge_wildcard_symbol_flow() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/barrel.ts"));
        let to = FileId::new(interner.intern("src/impl.ts"));

        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: Some(SymbolFlow::wildcard()),
            raw_specifier: None,
        };

        let flow = edge.symbol_flow.as_ref().unwrap();
        assert!(flow.is_wildcard);
    }

    #[test]
    fn file_edge_file_level_symbol_flow() {
        let mut interner = Interner::new();
        let from = FileId::new(interner.intern("src/app.ts"));
        let to = FileId::new(interner.intern("src/styles.css"));

        // File-level (side-effect) edges have no named symbols → symbol_flow is None.
        let edge = FileEdge {
            from,
            to,
            kind: EdgeKind::SideEffect,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        };

        assert!(edge.symbol_flow.is_none());
    }

    #[test]
    fn barrel_info_round_trips_through_annotations() {
        let info = BarrelInfo {
            has_star_export: true,
        };
        let mut annotations = Annotations::new();
        annotations.set(&BARREL, &info);

        let retrieved: BarrelInfo = annotations.get(&BARREL).unwrap();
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
        assert!(node.annotations.get(&BARREL).is_none());

        // Mutate to set barrel annotation
        let node_mut = graph.node_mut(file_id).unwrap();
        node_mut.annotations.set(
            &BARREL,
            &BarrelInfo {
                has_star_export: true,
            },
        );

        // Verify
        let node = graph.node(file_id).unwrap();
        let info: BarrelInfo = node.annotations.get(&BARREL).unwrap();
        assert!(info.has_star_export);
    }
}

/// Integration tests verifying that Pipeline::execute() creates SymbolFlow
/// on edges during the specifier resolution phase.
mod pipeline_symbolflow {
    use std::path::{Path, PathBuf};

    use soll_core::config::SollConfig;
    use soll_core::symbol_flow::SymbolFlow;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{FileId, MemoryFs};
    use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::types::EdgeKind;

    #[test]
    fn named_import_creates_named_symbol_flow() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/app.ts", "import { helper } from './util';");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/app.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let input = PipelineInput {
            files: &files,
            root,
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(SollConfig::default())
            .build(&input, &mut ReducerCache::new());

        let app_id = FileId::new(
            result
                .interner
                .lookup("src/app.ts")
                .expect("app.ts should be interned"),
        );
        let resolved_edges: Vec<_> = result
            .graph
            .imports(app_id)
            .filter(|e| e.kind == EdgeKind::Resolved)
            .collect();
        assert!(
            !resolved_edges.is_empty(),
            "should have resolved edge from app.ts"
        );

        let flow: &SymbolFlow = resolved_edges[0]
            .symbol_flow
            .as_ref()
            .expect("resolved edge should have SymbolFlow");
        assert!(!flow.is_wildcard, "named import should not be wildcard");
        assert!(
            !flow.names.is_empty(),
            "named import should have symbol names"
        );
    }

    #[test]
    fn star_reexport_creates_file_level_flow() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/barrel.ts", "export * from './impl';");
        fs.add_file("/project/src/impl.ts", "export function doStuff() {}");
        let files = vec![
            PathBuf::from("/project/src/barrel.ts"),
            PathBuf::from("/project/src/impl.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let input = PipelineInput {
            files: &files,
            root,
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(SollConfig::default())
            .build(&input, &mut ReducerCache::new());

        let barrel_id = FileId::new(
            result
                .interner
                .lookup("src/barrel.ts")
                .expect("barrel.ts should be interned"),
        );
        let resolved_edges: Vec<_> = result
            .graph
            .imports(barrel_id)
            .filter(|e| e.kind == EdgeKind::Resolved)
            .collect();
        assert!(
            !resolved_edges.is_empty(),
            "should have resolved edge from barrel.ts"
        );

        // export * has empty symbols vec -> symbol_flow is None (file-level)
        assert!(
            resolved_edges[0].symbol_flow.is_none(),
            "star re-export should produce no symbol_flow (file-level)"
        );
    }

    #[test]
    fn side_effect_import_creates_file_level_flow() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/app.ts", "import './polyfill';");
        fs.add_file("/project/src/polyfill.ts", "// polyfill code");
        let files = vec![
            PathBuf::from("/project/src/app.ts"),
            PathBuf::from("/project/src/polyfill.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let input = PipelineInput {
            files: &files,
            root,
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(SollConfig::default())
            .build(&input, &mut ReducerCache::new());

        let app_id = FileId::new(
            result
                .interner
                .lookup("src/app.ts")
                .expect("app.ts should be interned"),
        );
        let edges = result.graph.imports(app_id);
        // Side-effect imports have no symbol names → symbol_flow is None
        for edge in edges {
            if edge.kind == EdgeKind::Resolved || edge.kind == EdgeKind::Unresolved {
                assert!(
                    edge.symbol_flow.is_none(),
                    "side-effect import should have no symbol_flow"
                );
            }
        }
    }

    #[test]
    fn every_resolved_named_edge_has_symbol_flow() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file(
            "/project/src/index.ts",
            "import { a } from './a';\nimport { b } from './b';",
        );
        fs.add_file("/project/src/a.ts", "export const a = 1;");
        fs.add_file("/project/src/b.ts", "export const b = 2;");
        let files = vec![
            PathBuf::from("/project/src/index.ts"),
            PathBuf::from("/project/src/a.ts"),
            PathBuf::from("/project/src/b.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let input = PipelineInput {
            files: &files,
            root,
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(SollConfig::default())
            .build(&input, &mut ReducerCache::new());

        let index_id = FileId::new(
            result
                .interner
                .lookup("src/index.ts")
                .expect("index.ts should be interned"),
        );
        let edges = result.graph.imports(index_id);
        for edge in edges {
            // Named imports like `{ a }` and `{ b }` must have a symbol_flow with names.
            let flow = edge
                .symbol_flow
                .as_ref()
                .expect("named import edge should have symbol_flow");
            assert!(
                !flow.names.is_empty(),
                "named import edge should carry symbol names"
            );
        }
    }
}
