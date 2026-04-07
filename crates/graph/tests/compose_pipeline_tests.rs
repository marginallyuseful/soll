//! Tests for config-driven pipeline composition.

mod compose_pipeline {
    use filescope_core::config::FilescopeConfig;
    use filescope_graph::compose::compose_pipeline;

    #[test]
    fn default_config_includes_extension_probe() {
        let cfg = FilescopeConfig::default();
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExtensionProbe"),
            "default config should include ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn default_config_includes_workspace() {
        let cfg = FilescopeConfig::default();
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("Workspace"),
            "default config should include Workspace: {debug}"
        );
    }

    #[test]
    fn default_config_includes_barrel_classifier() {
        let cfg = FilescopeConfig::default();
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("BarrelClassifier"),
            "default config should include BarrelClassifier: {debug}"
        );
    }

    #[test]
    fn file_relative_false_excludes_extension_probe() {
        let mut cfg = FilescopeConfig::default();
        cfg.resolve.file_relative = false;
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("ExtensionProbe"),
            "file_relative=false should exclude ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn workspaces_false_excludes_workspace() {
        let mut cfg = FilescopeConfig::default();
        cfg.resolve.workspaces = false;
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("Workspace"),
            "workspaces=false should exclude Workspace: {debug}"
        );
    }

    #[test]
    fn barrels_false_excludes_barrel_classifier() {
        let mut cfg = FilescopeConfig::default();
        cfg.analysis.barrels = false;
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("BarrelClassifier"),
            "barrels=false should exclude BarrelClassifier: {debug}"
        );
    }

    #[test]
    fn all_disabled_only_has_exact_match() {
        let mut cfg = FilescopeConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;
        cfg.analysis.barrels = false;
        let pipeline = compose_pipeline(&cfg, None);
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExactMatch"),
            "all disabled should still have ExactMatch"
        );
        assert!(
            !debug.contains("ExtensionProbe"),
            "all disabled should have no ExtensionProbe"
        );
        assert!(
            !debug.contains("Workspace"),
            "all disabled should have no Workspace"
        );
        assert!(
            !debug.contains("BarrelClassifier"),
            "all disabled should have no BarrelClassifier"
        );
    }
}
