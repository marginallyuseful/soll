//! Tests for wiring FilescopeConfig into FactsPipelineBuilder.

mod config_pipeline_wiring {
    use std::path::{Path, PathBuf};

    use filescope_core::config::FilescopeConfig;
    use filescope_core::workspace::WorkspaceTopology;
    use filescope_core::MemoryFs;
    use filescope_graph::facts_pipeline::FactsPipelineBuilder;
    use filescope_graph::types::EdgeKind;

    /// Helper: build a minimal graph with two TS files to verify the pipeline runs.
    fn build_with_config(config: FilescopeConfig) -> (usize, usize) {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/index.ts", "export const x = 1;");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/index.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(config)
            .build(&files, root, &topology, &fs, None, None, None);
        (result.graph.node_count(), result.graph.edge_count())
    }

    #[test]
    fn default_config_produces_valid_graph() {
        let (nodes, _edges) = build_with_config(FilescopeConfig::default());
        assert_eq!(nodes, 2, "should have 2 nodes from 2 files");
    }

    #[test]
    fn with_config_accepts_custom_config() {
        let mut cfg = FilescopeConfig::default();
        cfg.resolve.workspaces = false;
        let (nodes, _edges) = build_with_config(cfg);
        assert_eq!(nodes, 2);
    }

    #[test]
    fn all_reducers_disabled_still_builds_graph() {
        let mut cfg = FilescopeConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;
        cfg.analysis.barrels = false;
        let (nodes, _edges) = build_with_config(cfg);
        assert_eq!(nodes, 2);
    }

    #[test]
    fn config_with_import_resolves_edge() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/index.ts", "import { helper } from './util';");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/index.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(FilescopeConfig::default())
            .build(&files, root, &topology, &fs, None, None, None);
        assert!(
            result.graph.edge_count() > 0,
            "default config should resolve the import edge"
        );
    }

    #[test]
    fn file_relative_false_skips_import_resolution() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/index.ts", "import { helper } from './util';");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/index.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut cfg = FilescopeConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;

        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(cfg)
            .build(&files, root, &topology, &fs, None, None, None);

        // With all specifier reducers disabled, the import should go to Unresolved.
        // Check that no Resolved edge exists from index.ts to util.ts.
        let index_id = result
            .interner
            .lookup("src/index.ts")
            .map(filescope_core::FileId::new);
        let util_id = result
            .interner
            .lookup("src/util.ts")
            .map(filescope_core::FileId::new);

        if let (Some(iid), Some(uid)) = (index_id, util_id) {
            let resolved_to_util: Vec<_> = result
                .graph
                .imports(iid)
                .iter()
                .filter(|e| e.to == uid && e.kind == EdgeKind::Resolved)
                .collect();
            assert!(
                resolved_to_util.is_empty(),
                "file_relative=false should not resolve ./util to src/util.ts"
            );
        }
    }
}
