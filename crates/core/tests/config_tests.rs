//! Tests for `SollConfig`, `ResolveConfig`, and `AnalysisConfig`.

mod config_struct {
    use soll_core::config::{AnalysisConfig, ResolveConfig, SollConfig};

    #[test]
    fn default_config_has_expected_values() {
        let cfg = SollConfig::default();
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
        assert!(!r.package_manager);
    }

    #[test]
    fn default_analysis_config() {
        let a = AnalysisConfig::default();
        assert!(a.barrels);
    }

    #[test]
    fn config_clone_eq() {
        let cfg = SollConfig::default();
        let cfg2 = cfg.clone();
        assert_eq!(cfg, cfg2);
    }

    #[test]
    fn config_debug_format() {
        let cfg = SollConfig::default();
        let debug = format!("{:?}", cfg);
        assert!(debug.contains("SollConfig"));
        assert!(debug.contains("ResolveConfig"));
        assert!(debug.contains("AnalysisConfig"));
    }

    #[test]
    fn content_hash_is_deterministic() {
        let cfg1 = SollConfig::default();
        let cfg2 = SollConfig::default();
        assert_eq!(cfg1.content_hash(), cfg2.content_hash());
    }

    #[test]
    fn content_hash_changes_on_different_config() {
        let cfg1 = SollConfig::default();
        let mut cfg2 = SollConfig::default();
        cfg2.resolve.workspaces = false;
        assert_ne!(cfg1.content_hash(), cfg2.content_hash());
    }

    #[test]
    fn content_hash_is_nonzero() {
        let cfg = SollConfig::default();
        assert_ne!(cfg.content_hash(), 0);
    }

    #[test]
    fn serde_round_trip_toml() {
        let cfg = SollConfig::default();
        let toml_str = toml::to_string(&cfg).expect("serialize");
        let parsed: SollConfig = toml::from_str(&toml_str).expect("deserialize");
        assert_eq!(cfg, parsed);
    }

    #[test]
    fn serde_kebab_case_field_names() {
        let cfg = SollConfig::default();
        let toml_str = toml::to_string(&cfg).expect("serialize");
        // TOML keys should use kebab-case, not snake_case
        assert!(toml_str.contains("file-relative"));
        assert!(toml_str.contains("tsconfig-paths"));
        assert!(!toml_str.contains("file_relative"));
        assert!(!toml_str.contains("tsconfig_paths"));
    }

    #[test]
    fn empty_toml_deserializes_to_default() {
        let parsed: SollConfig = toml::from_str("").expect("deserialize empty");
        assert_eq!(parsed, SollConfig::default());
    }

    #[test]
    fn partial_toml_uses_defaults_for_missing() {
        let toml_str = "[resolve]\nworkspaces = false\n";
        let parsed: SollConfig = toml::from_str(toml_str).expect("deserialize partial");
        assert!(!parsed.resolve.workspaces);
        // Other fields should still have defaults
        assert!(parsed.resolve.file_relative);
        assert!(!parsed.resolve.tsconfig_paths);
        assert!(parsed.analysis.barrels);
    }

    #[test]
    fn unknown_top_level_key_silently_ignored() {
        // After removing `deny_unknown_fields` from SollConfig (required for
        // PluginConfig's `#[serde(flatten)]`), unknown top-level keys are
        // silently ignored rather than rejected. This is a trade-off: we
        // lose typo detection at the top level but gain the ability to use
        // `[plugins]` with arbitrary plugin-name keys.
        let toml_str = "unknown-key = true\n";
        let result: Result<SollConfig, _> = toml::from_str(toml_str);
        assert!(
            result.is_ok(),
            "unknown top-level key should be silently ignored"
        );
    }

    #[test]
    fn unknown_resolve_key_is_error() {
        let toml_str = "[resolve]\nunknown-key = true\n";
        let result: Result<SollConfig, _> = toml::from_str(toml_str);
        assert!(result.is_err(), "unknown resolve key should be rejected");
    }

    #[test]
    fn vitest_factory_mock_exclusion_is_on_by_default() {
        let config = SollConfig::from_toml("[analysis]\nbarrels = false\n").unwrap();

        assert!(SollConfig::default().analysis.vitest_factory_mock_exclusion);
        assert!(config.analysis.vitest_factory_mock_exclusion);
    }

    #[test]
    fn vitest_factory_mock_exclusion_can_be_turned_off() {
        let config =
            SollConfig::from_toml("[analysis]\nvitest-factory-mock-exclusion = false\n").unwrap();

        assert!(!config.analysis.vitest_factory_mock_exclusion);
        assert_ne!(config.content_hash(), SollConfig::default().content_hash());
    }

    #[test]
    fn unknown_analysis_key_is_error() {
        let toml_str = "[analysis]\nunknown-key = true\n";
        let result: Result<SollConfig, _> = toml::from_str(toml_str);
        assert!(result.is_err(), "unknown analysis key should be rejected");
    }
}

mod config_parsing {
    use soll_core::config::SollConfig;
    use soll_core::vfs::MemoryFs;
    use std::path::Path;

    #[test]
    fn from_toml_valid_full_config() {
        let toml_str = r#"
[resolve]
file-relative = false
tsconfig-paths = true
workspaces = false

[analysis]
barrels = false
"#;
        let cfg = SollConfig::from_toml(toml_str).expect("valid TOML should parse");
        assert!(!cfg.resolve.file_relative);
        assert!(cfg.resolve.tsconfig_paths);
        assert!(!cfg.resolve.workspaces);
        assert!(!cfg.analysis.barrels);
    }

    #[test]
    fn from_toml_empty_string_returns_default() {
        let cfg = SollConfig::from_toml("").expect("empty should parse to default");
        assert_eq!(cfg, SollConfig::default());
    }

    #[test]
    fn from_toml_partial_config_fills_defaults() {
        let toml_str = "[resolve]\nworkspaces = false\n";
        let cfg = SollConfig::from_toml(toml_str).expect("partial should parse");
        assert!(!cfg.resolve.workspaces);
        assert!(cfg.resolve.file_relative);
        assert!(cfg.analysis.barrels);
    }

    #[test]
    fn from_toml_unknown_top_level_key_silently_ignored() {
        // With `deny_unknown_fields` removed from SollConfig (required for
        // PluginConfig's `#[serde(flatten)]`), top-level keys that don't
        // match a PluginEntry variant are silently dropped by serde's
        // flatten + untagged combination. This is a known serde behavior.
        let toml_str = "bogus = 42\n";
        let result = SollConfig::from_toml(toml_str);
        assert!(
            result.is_ok(),
            "non-matching top-level values are silently dropped"
        );
    }

    #[test]
    fn from_toml_unknown_resolve_key_returns_error() {
        // Sub-section structs still have `deny_unknown_fields`, so unknown
        // keys inside `[resolve]` are rejected.
        let toml_str = "[resolve]\nbogus = true\n";
        let result = SollConfig::from_toml(toml_str);
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(
            err.contains("unknown"),
            "error should mention unknown key: {err}"
        );
    }

    #[test]
    fn from_toml_invalid_syntax_returns_error() {
        let toml_str = "[resolve\nbroken";
        let result = SollConfig::from_toml(toml_str);
        assert!(result.is_err());
    }

    #[test]
    fn load_or_default_missing_file_returns_default() {
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let cfg = SollConfig::load_or_default(root, &fs);
        assert_eq!(cfg, SollConfig::default());
    }

    #[test]
    fn load_or_default_reads_soll_toml() {
        let mut fs = MemoryFs::new();
        fs.add_file("/project/soll.toml", "[resolve]\nworkspaces = false\n");
        let root = Path::new("/project");
        let cfg = SollConfig::load_or_default(root, &fs);
        assert!(!cfg.resolve.workspaces);
        assert!(cfg.resolve.file_relative);
    }

    #[test]
    fn load_or_default_empty_file_returns_default() {
        let mut fs = MemoryFs::new();
        fs.add_file("/project/soll.toml", "");
        let root = Path::new("/project");
        let cfg = SollConfig::load_or_default(root, &fs);
        assert_eq!(cfg, SollConfig::default());
    }

    #[test]
    #[should_panic(expected = "soll.toml")]
    fn load_or_default_invalid_toml_panics() {
        let mut fs = MemoryFs::new();
        // Use an unknown key inside [resolve] which still has deny_unknown_fields.
        fs.add_file("/project/soll.toml", "[resolve]\nbogus-key = true\n");
        let root = Path::new("/project");
        let _cfg = SollConfig::load_or_default(root, &fs);
    }
}
