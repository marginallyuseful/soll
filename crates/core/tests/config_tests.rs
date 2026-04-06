//! Tests for `FilescopeConfig`, `ResolveConfig`, and `AnalysisConfig`.

mod config_struct {
    use filescope_core::config::{AnalysisConfig, FilescopeConfig, ResolveConfig};

    #[test]
    fn default_config_has_expected_values() {
        let cfg = FilescopeConfig::default();
        assert!(cfg.resolve.file_relative);
        assert!(!cfg.resolve.tsconfig_paths);
        assert!(cfg.resolve.workspaces);
        assert!(cfg.analysis.barrels);
    }

    #[test]
    fn default_resolve_config() {
        let r = ResolveConfig::default();
        assert!(r.file_relative);
        assert!(!r.tsconfig_paths);
        assert!(r.workspaces);
    }

    #[test]
    fn default_analysis_config() {
        let a = AnalysisConfig::default();
        assert!(a.barrels);
    }

    #[test]
    fn config_clone_eq() {
        let cfg = FilescopeConfig::default();
        let cfg2 = cfg.clone();
        assert_eq!(cfg, cfg2);
    }

    #[test]
    fn config_debug_format() {
        let cfg = FilescopeConfig::default();
        let debug = format!("{:?}", cfg);
        assert!(debug.contains("FilescopeConfig"));
        assert!(debug.contains("ResolveConfig"));
        assert!(debug.contains("AnalysisConfig"));
    }

    #[test]
    fn content_hash_is_deterministic() {
        let cfg1 = FilescopeConfig::default();
        let cfg2 = FilescopeConfig::default();
        assert_eq!(cfg1.content_hash(), cfg2.content_hash());
    }

    #[test]
    fn content_hash_changes_on_different_config() {
        let cfg1 = FilescopeConfig::default();
        let mut cfg2 = FilescopeConfig::default();
        cfg2.resolve.workspaces = false;
        assert_ne!(cfg1.content_hash(), cfg2.content_hash());
    }

    #[test]
    fn content_hash_is_nonzero() {
        let cfg = FilescopeConfig::default();
        assert_ne!(cfg.content_hash(), 0);
    }

    #[test]
    fn serde_round_trip_toml() {
        let cfg = FilescopeConfig::default();
        let toml_str = toml::to_string(&cfg).expect("serialize");
        let parsed: FilescopeConfig = toml::from_str(&toml_str).expect("deserialize");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn serde_kebab_case_field_names() {
        let cfg = FilescopeConfig::default();
        let toml_str = toml::to_string(&cfg).expect("serialize");
        // TOML keys should use kebab-case, not snake_case
        assert!(toml_str.contains("file-relative"));
        assert!(toml_str.contains("tsconfig-paths"));
        assert!(!toml_str.contains("file_relative"));
        assert!(!toml_str.contains("tsconfig_paths"));
    }

    #[test]
    fn empty_toml_deserializes_to_default() {
        let parsed: FilescopeConfig = toml::from_str("").expect("deserialize empty");
        assert_eq!(parsed, FilescopeConfig::default());
    }

    #[test]
    fn partial_toml_uses_defaults_for_missing() {
        let toml_str = "[resolve]\nworkspaces = false\n";
        let parsed: FilescopeConfig = toml::from_str(toml_str).expect("deserialize partial");
        assert!(!parsed.resolve.workspaces);
        // Other fields should still have defaults
        assert!(parsed.resolve.file_relative);
        assert!(!parsed.resolve.tsconfig_paths);
        assert!(parsed.analysis.barrels);
    }

    #[test]
    fn unknown_top_level_key_is_error() {
        let toml_str = "unknown-key = true\n";
        let result: Result<FilescopeConfig, _> = toml::from_str(toml_str);
        assert!(result.is_err(), "unknown top-level key should be rejected");
    }

    #[test]
    fn unknown_resolve_key_is_error() {
        let toml_str = "[resolve]\nunknown-key = true\n";
        let result: Result<FilescopeConfig, _> = toml::from_str(toml_str);
        assert!(result.is_err(), "unknown resolve key should be rejected");
    }

    #[test]
    fn unknown_analysis_key_is_error() {
        let toml_str = "[analysis]\nunknown-key = true\n";
        let result: Result<FilescopeConfig, _> = toml::from_str(toml_str);
        assert!(result.is_err(), "unknown analysis key should be rejected");
    }
}
