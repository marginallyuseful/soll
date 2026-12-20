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

    const DEPRECATED_KEY_VALUES: [&str; 6] =
        ["true", "false", "\"yes\"", "3", "[1, 2]", "{ a = 1 }"];

    #[test]
    fn from_toml_accepts_any_value_of_the_deprecated_tsconfig_paths_key() {
        for value in DEPRECATED_KEY_VALUES {
            let toml_text = format!("[resolve]\ntsconfig-paths = {value}\n");

            let cfg = SollConfig::from_toml(&toml_text)
                .unwrap_or_else(|e| panic!("tsconfig-paths = {value}: {e}"));

            assert_eq!(cfg, SollConfig::default(), "{value}");
        }
    }

    #[test]
    fn from_toml_keeps_the_other_resolve_values_next_to_the_deprecated_key() {
        let cfg = SollConfig::from_toml("[resolve]\ntsconfig-paths = true\nworkspaces = false\n")
            .expect("the key must load");

        assert_eq!(
            cfg,
            SollConfig::from_toml("[resolve]\nworkspaces = false\n").unwrap()
        );
    }

    #[test]
    fn content_hash_is_the_same_with_and_without_the_deprecated_key() {
        let hash = |toml_text: &str| SollConfig::from_toml(toml_text).unwrap().content_hash();
        let without_key = hash("");

        for value in DEPRECATED_KEY_VALUES {
            let toml_text = format!("[resolve]\ntsconfig-paths = {value}\n");

            assert_eq!(hash(&toml_text), without_key, "{value}");
        }
    }

    #[test]
    fn from_toml_still_rejects_an_unknown_resolve_key_next_to_the_deprecated_key() {
        let result = SollConfig::from_toml("[resolve]\ntsconfig-paths = true\nbogus = true\n");

        let err = result.expect_err("an unknown resolve key must stay an error");
        assert!(err.contains("bogus"), "{err}");
    }

    #[test]
    fn from_toml_names_the_line_of_an_unknown_resolve_key() {
        let result = SollConfig::from_toml("[resolve]\nbogus = true\n");

        let err = result.expect_err("an unknown resolve key must stay an error");
        assert!(err.contains("line 2"), "{err}");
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
        let (cfg, _warnings) = SollConfig::load_or_default(root, &fs);
        assert_eq!(cfg, SollConfig::default());
    }

    #[test]
    fn load_or_default_reads_soll_toml() {
        let mut fs = MemoryFs::new();
        fs.add_file("/project/soll.toml", "[resolve]\nworkspaces = false\n");
        let root = Path::new("/project");
        let (cfg, _warnings) = SollConfig::load_or_default(root, &fs);
        assert!(!cfg.resolve.workspaces);
        assert!(cfg.resolve.file_relative);
    }

    #[test]
    fn load_or_default_empty_file_returns_default() {
        let mut fs = MemoryFs::new();
        fs.add_file("/project/soll.toml", "");
        let root = Path::new("/project");
        let (cfg, _warnings) = SollConfig::load_or_default(root, &fs);
        assert_eq!(cfg, SollConfig::default());
    }

    #[test]
    #[should_panic(expected = "soll.toml")]
    fn load_or_default_invalid_toml_panics() {
        let mut fs = MemoryFs::new();
        // Use an unknown key inside [resolve] which still has deny_unknown_fields.
        fs.add_file("/project/soll.toml", "[resolve]\nbogus-key = true\n");
        let root = Path::new("/project");
        let _loaded = SollConfig::load_or_default(root, &fs);
    }
}

mod content_hash_stability {
    use soll_core::config::SollConfig;
    use std::collections::HashSet;

    const PLUGINS_FORWARD: &str = r#"
[plugins]
bun = true
dynamic-imports = true
gha = true
jest = false
kotlin = true
php = true
rust = true

[plugins.vitest]
alias-resolution = false
config-resolution = true
in-source-testing = true
mock-detection = true

[plugins.generated]
files = ["dist/*.js", "build/*.js"]
sources = ["src/a.ts", "src/b.ts"]
"#;

    const PLUGINS_REVERSED: &str = r#"
[plugins]
rust = true
php = true
kotlin = true
jest = false
gha = true
dynamic-imports = true
bun = true

[plugins.generated]
sources = ["src/a.ts", "src/b.ts"]
files = ["dist/*.js", "build/*.js"]

[plugins.vitest]
mock-detection = true
in-source-testing = true
config-resolution = true
alias-resolution = false
"#;

    fn parse(toml_str: &str) -> SollConfig {
        SollConfig::from_toml(toml_str).expect("valid TOML should parse")
    }

    #[test]
    fn content_hash_is_equal_across_repeated_parses() {
        let hashes: HashSet<u64> = (0..20)
            .map(|_| parse(PLUGINS_FORWARD).content_hash())
            .collect();
        assert_eq!(
            hashes.len(),
            1,
            "20 parses of one soll.toml produced {} different hashes: {hashes:?}",
            hashes.len()
        );
    }

    #[test]
    fn content_hash_ignores_plugin_key_order() {
        for round in 0..20 {
            let forward = parse(PLUGINS_FORWARD).content_hash();
            let reversed = parse(PLUGINS_REVERSED).content_hash();
            assert_eq!(
                forward, reversed,
                "round {round}: hash depends on the key order of [plugins]"
            );
        }
    }

    #[test]
    fn canonical_toml_lists_plugin_names_in_sorted_order() {
        let canonical = toml::to_string(&parse(PLUGINS_FORWARD)).expect("serialize");
        let plugin_section = canonical
            .split("[plugins]")
            .nth(1)
            .expect("canonical TOML has a [plugins] section");
        let names: Vec<&str> = plugin_section
            .lines()
            .take_while(|line| !line.starts_with('['))
            .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
            .collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        assert_eq!(names, sorted, "plugin names are not in sorted order");
        assert!(
            names.len() >= 7,
            "expected the boolean plugin entries: {names:?}"
        );
    }

    #[test]
    fn canonical_toml_lists_feature_names_in_sorted_order() {
        for round in 0..20 {
            let canonical = toml::to_string(&parse(PLUGINS_FORWARD)).expect("serialize");
            let features_section = canonical
                .split("[plugins.vitest]")
                .nth(1)
                .expect("canonical TOML has a [plugins.vitest] section");
            let names: Vec<&str> = features_section
                .lines()
                .skip(1)
                .take_while(|line| !line.starts_with('[') && !line.is_empty())
                .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
                .collect();
            let mut sorted = names.clone();
            sorted.sort_unstable();
            assert_eq!(
                names, sorted,
                "round {round}: feature names are not in sorted order"
            );
            assert_eq!(names.len(), 4, "expected four feature entries: {names:?}");
        }
    }
}

mod config_warnings {
    use std::path::Path;

    use soll_core::config::{ConfigWarning, SollConfig, TSCONFIG_PATHS_NO_EFFECT_WARNING};
    use soll_core::MemoryFs;

    fn load(soll_toml: Option<&str>) -> Vec<ConfigWarning> {
        let mut fs = MemoryFs::new();
        if let Some(content) = soll_toml {
            fs.add_file("/project/soll.toml", content);
        }
        SollConfig::load_or_default(Path::new("/project"), &fs).1
    }

    #[test]
    fn load_returns_the_warning_for_a_soll_toml_that_sets_tsconfig_paths() {
        for value in ["true", "false"] {
            let warnings = load(Some(&format!("[resolve]\ntsconfig-paths = {value}\n")));

            assert_eq!(
                warnings,
                vec![ConfigWarning::TsconfigPathsHasNoEffect],
                "{value}"
            );
        }
    }

    #[test]
    fn load_returns_no_warning_without_the_key() {
        assert_eq!(load(Some("[resolve]\nworkspaces = true\n")), vec![]);
        assert_eq!(load(Some("")), vec![]);
        assert_eq!(load(None), vec![]);
    }

    #[test]
    fn load_returns_one_warning_for_any_value_of_the_key() {
        for value in ["true", "false", "\"yes\"", "3", "[1, 2]", "{ a = 1 }"] {
            let warnings = load(Some(&format!("[resolve]\ntsconfig-paths = {value}\n")));

            assert_eq!(
                warnings,
                vec![ConfigWarning::TsconfigPathsHasNoEffect],
                "{value}"
            );
        }
    }

    #[test]
    fn each_load_returns_the_warning_again() {
        let soll_toml = Some("[resolve]\ntsconfig-paths = true\n");

        assert_eq!(load(soll_toml).len(), 1);
        assert_eq!(load(soll_toml).len(), 1);
    }

    #[test]
    fn enable_provision_returns_the_warning_for_tsconfig_paths_only() {
        let mut config = SollConfig::core_only();

        assert_eq!(
            config.enable_provision("tsconfig-paths"),
            Ok(vec![ConfigWarning::TsconfigPathsHasNoEffect])
        );
        assert_eq!(config.enable_provision("file-relative"), Ok(vec![]));
        assert!(config.enable_provision("nonexistent").is_err());
    }

    #[test]
    fn the_warning_text_is_the_published_message() {
        assert_eq!(
            ConfigWarning::TsconfigPathsHasNoEffect.to_string(),
            TSCONFIG_PATHS_NO_EFFECT_WARNING
        );
    }
}
