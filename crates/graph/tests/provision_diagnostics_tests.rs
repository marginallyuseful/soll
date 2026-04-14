//! Tests for PROVISION_AVAILABLE diagnostics.

mod provision_diagnostics {
    use std::path::{Path, PathBuf};

    use soll_core::config::SollConfig;
    use soll_core::error::ErrorCode;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::MemoryFs;
    use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
    use soll_graph::reducer::cache::ReducerCache;

    #[test]
    fn extensionless_with_extension_probing_disabled_emits_diagnostic() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        // Extensionless import: ./util (without .ts)
        fs.add_file("/project/src/app.ts", "import { helper } from './util';");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/app.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        // Disable file_relative (which gates ExtensionProbeReducer)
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
        let (result, _) = FactsPipelineBuilder::new()
            .with_config(cfg)
            .build(&input, &mut ReducerCache::new());

        let provision_diags: Vec<_> = result
            .diagnostics
            .diagnostics()
            .iter()
            .filter(|d| d.code == ErrorCode::ProvisionAvailable)
            .collect();

        assert!(
            !provision_diags.is_empty(),
            "should emit ProvisionAvailable diagnostic for extensionless import when file_relative is disabled"
        );

        // The diagnostic should mention the provision name
        let msg = &provision_diags[0].message;
        assert!(
            msg.contains("file-relative")
                || msg.contains("file_relative")
                || msg.contains("extension"),
            "diagnostic should mention the provision: {msg}"
        );
    }

    #[test]
    fn extensionless_with_extension_probing_enabled_no_diagnostic() {
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/app.ts", "import { helper } from './util';");
        fs.add_file("/project/src/util.ts", "export function helper() {}");
        let files = vec![
            PathBuf::from("/project/src/app.ts"),
            PathBuf::from("/project/src/util.ts"),
        ];
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        // Default config has file_relative = true
        let cfg = SollConfig::default();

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
        let (result, _) = FactsPipelineBuilder::new()
            .with_config(cfg)
            .build(&input, &mut ReducerCache::new());

        let provision_diags: Vec<_> = result
            .diagnostics
            .diagnostics()
            .iter()
            .filter(|d| d.code == ErrorCode::ProvisionAvailable)
            .collect();

        assert!(
            provision_diags.is_empty(),
            "should not emit ProvisionAvailable when extension probing is enabled"
        );
    }

    #[test]
    fn provision_available_is_warning() {
        assert!(
            ErrorCode::ProvisionAvailable.is_warning(),
            "ProvisionAvailable should be classified as a warning"
        );
    }
}
