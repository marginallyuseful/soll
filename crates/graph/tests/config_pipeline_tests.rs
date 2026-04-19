//! Tests for wiring SollConfig into FactsPipelineBuilder.

mod config_pipeline_wiring {
    use std::path::{Path, PathBuf};

    use soll_core::config::SollConfig;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::MemoryFs;
    use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::types::EdgeKind;

    /// Helper: build a minimal graph with two TS files to verify the pipeline runs.
    fn build_with_config(config: SollConfig) -> (usize, usize) {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/index.ts", "export const x = 1;");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/index.ts"),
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
            .with_config(config)
            .build(&input, &mut ReducerCache::new());
        (result.graph.node_count(), result.graph.edge_count())
    }

    #[test]
    fn default_config_produces_valid_graph() {
        let (nodes, _edges) = build_with_config(SollConfig::default());
        assert_eq!(nodes, 2, "should have 2 nodes from 2 files");
    }

    #[test]
    fn with_config_accepts_custom_config() {
        let mut cfg = SollConfig::default();
        cfg.resolve.workspaces = false;
        let (nodes, _edges) = build_with_config(cfg);
        assert_eq!(nodes, 2);
    }

    #[test]
    fn all_reducers_disabled_still_builds_graph() {
        let mut cfg = SollConfig::default();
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

        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;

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
            .with_config(cfg)
            .build(&input, &mut ReducerCache::new());

        // With all specifier reducers disabled, the import should go to Unresolved.
        // Check that no Resolved edge exists from index.ts to util.ts.
        let index_id = result
            .interner
            .lookup("src/index.ts")
            .map(soll_core::FileId::new);
        let util_id = result
            .interner
            .lookup("src/util.ts")
            .map(soll_core::FileId::new);

        if let (Some(iid), Some(uid)) = (index_id, util_id) {
            let resolved_to_util: Vec<_> = result
                .graph
                .imports(iid)
                .filter(|e| e.to == uid && e.kind == EdgeKind::Resolved)
                .collect();
            assert!(
                resolved_to_util.is_empty(),
                "file_relative=false should not resolve ./util to src/util.ts"
            );
        }
    }
}

/// Tests for the config-driven pipeline composition with the full reducer ordering.
mod core_pipeline_composition {
    use soll_core::config::SollConfig;
    use soll_graph::compose::{compose_pipeline, PluginReducers};

    #[test]
    fn always_includes_exact_match() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExactMatch"),
            "ExactMatch must always be present: {debug}"
        );
    }

    #[test]
    fn all_disabled_still_has_exact_match() {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;
        cfg.analysis.barrels = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExactMatch"),
            "ExactMatch must always be present even when all disabled: {debug}"
        );
    }

    #[test]
    fn file_relative_includes_file_relative_reducer() {
        let cfg = SollConfig::default(); // file_relative defaults to true
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("FileRelative"),
            "file_relative=true should include FileRelative: {debug}"
        );
    }

    #[test]
    fn file_relative_false_excludes_file_relative_reducer() {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("FileRelative"),
            "file_relative=false should exclude FileRelative: {debug}"
        );
    }

    #[test]
    fn file_relative_includes_extension_probe() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExtensionProbe"),
            "file_relative=true should include ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn file_relative_false_excludes_extension_probe() {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("ExtensionProbe"),
            "file_relative=false should exclude ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn ordering_exact_match_before_file_relative() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        let exact_pos = debug.find("ExactMatch").expect("ExactMatch missing");
        let relative_pos = debug.find("FileRelative").expect("FileRelative missing");
        assert!(
            exact_pos < relative_pos,
            "ExactMatch should come before FileRelative in the pipeline"
        );
    }

    #[test]
    fn ordering_file_relative_before_extension_probe() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        let relative_pos = debug.find("FileRelative").expect("FileRelative missing");
        let probe_pos = debug
            .find("ExtensionProbe")
            .expect("ExtensionProbe missing");
        assert!(
            relative_pos < probe_pos,
            "FileRelative should come before ExtensionProbe in the pipeline"
        );
    }
}
