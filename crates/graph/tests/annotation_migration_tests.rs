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

/// Integration tests verifying that Pipeline::execute() creates SymbolFlow
/// annotations on edges during the specifier resolution phase.
mod pipeline_symbolflow {
    use std::path::{Path, PathBuf};

    use filescope_core::config::FilescopeConfig;
    use filescope_core::symbol_flow::{SymbolFlow, SYMBOL_FLOW_KEY};
    use filescope_core::workspace::WorkspaceTopology;
    use filescope_core::{FileId, MemoryFs};
    use filescope_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
    use filescope_graph::reducer::cache::ReducerCache;
    use filescope_graph::types::EdgeKind;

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
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(FilescopeConfig::default())
            .build(&input, &mut ReducerCache::new());

        let app_id = FileId::new(
            result
                .interner
                .lookup("src/app.ts")
                .expect("app.ts should be interned"),
        );
        let edges = result.graph.imports(app_id);
        let resolved_edges: Vec<_> = edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Resolved)
            .collect();
        assert!(
            !resolved_edges.is_empty(),
            "should have resolved edge from app.ts"
        );

        let flow: SymbolFlow = resolved_edges[0]
            .annotations
            .get(SYMBOL_FLOW_KEY)
            .expect("resolved edge should have SymbolFlow annotation");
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
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(FilescopeConfig::default())
            .build(&input, &mut ReducerCache::new());

        let barrel_id = FileId::new(
            result
                .interner
                .lookup("src/barrel.ts")
                .expect("barrel.ts should be interned"),
        );
        let edges = result.graph.imports(barrel_id);
        let resolved_edges: Vec<_> = edges
            .iter()
            .filter(|e| e.kind == EdgeKind::Resolved)
            .collect();
        assert!(
            !resolved_edges.is_empty(),
            "should have resolved edge from barrel.ts"
        );

        let flow: SymbolFlow = resolved_edges[0]
            .annotations
            .get(SYMBOL_FLOW_KEY)
            .expect("re-export edge should have SymbolFlow annotation");
        // export * has empty symbols vec -> file_level flow
        assert!(
            flow.is_file_level(),
            "star re-export should produce file-level flow (empty names, not wildcard)"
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
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(FilescopeConfig::default())
            .build(&input, &mut ReducerCache::new());

        let app_id = FileId::new(
            result
                .interner
                .lookup("src/app.ts")
                .expect("app.ts should be interned"),
        );
        let edges = result.graph.imports(app_id);
        // Side-effect imports have no symbol names
        for edge in edges {
            if edge.kind == EdgeKind::Resolved || edge.kind == EdgeKind::Unresolved {
                let flow: SymbolFlow = edge
                    .annotations
                    .get(SYMBOL_FLOW_KEY)
                    .expect("edge should have SymbolFlow annotation");
                assert!(
                    flow.is_file_level(),
                    "side-effect import should produce file-level flow"
                );
            }
        }
    }

    #[test]
    fn every_resolved_edge_has_symbol_flow_annotation() {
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
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(FilescopeConfig::default())
            .build(&input, &mut ReducerCache::new());

        let index_id = FileId::new(
            result
                .interner
                .lookup("src/index.ts")
                .expect("index.ts should be interned"),
        );
        let edges = result.graph.imports(index_id);
        for edge in edges {
            let flow: Option<SymbolFlow> = edge.annotations.get(SYMBOL_FLOW_KEY);
            assert!(
                flow.is_some(),
                "every edge should have a SymbolFlow annotation, but edge to {:?} does not",
                edge.to
            );
        }
    }
}
