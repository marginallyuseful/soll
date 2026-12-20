//! Tests for the `soll diagnose` command.

#[cfg(test)]
mod diagnose {
    use soll_cli::diagnose::{generate_toml_recommendation, DiagnoseResult};
    use soll_core::config::SollConfig;
    use std::collections::{BTreeMap, HashMap, HashSet};

    #[test]
    fn empty_attribution_recommends_core_only() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        // Should have all resolve fields false (core only needs no provisions)
        assert!(toml.contains("[resolve]"));
        assert!(toml.contains("file-relative = false"));
        assert!(toml.contains("workspaces = false"));
    }

    #[test]
    fn ts_replay_wins_do_not_write_the_tsconfig_paths_key() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("TsReplay".to_string(), 5);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(!toml.contains("tsconfig-paths"), "{toml}");
    }

    #[test]
    fn file_relative_wins_enables_file_relative() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("FileRelative".to_string(), 5);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("file-relative = true"));
    }

    #[test]
    fn extension_probe_wins_enables_file_relative() {
        // ExtensionProbe is gated by file-relative in compose_pipeline
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("ExtensionProbe".to_string(), 10);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("file-relative = true"));
    }

    #[test]
    fn workspace_wins_enables_workspaces() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("Workspace".to_string(), 3);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("workspaces = true"));
    }

    #[test]
    fn tsconfig_wins_enables_tsconfig_paths() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("TsReplay".to_string(), 1);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("tsconfig-paths = true"));
    }

    #[test]
    fn package_manager_wins_enables_package_manager() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("PackageManager".to_string(), 7);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("package-manager = true"));
    }

    #[test]
    fn barrel_annotations_enable_barrels() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: true,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("barrels = true"));
    }

    #[test]
    fn no_barrel_annotations_disables_barrels() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("barrels = false"));
    }

    #[test]
    fn toml_output_has_evidence_comments() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("FileRelative".to_string(), 42);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        // Should contain a comment explaining why file-relative is enabled
        assert!(
            toml.contains("# FileRelative resolved 42 specifier"),
            "TOML should have evidence comment for FileRelative"
        );
    }

    #[test]
    fn full_diagnose_result_produces_valid_toml() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("FileRelative".to_string(), 10);
        reducer_wins.insert("ExtensionProbe".to_string(), 5);
        reducer_wins.insert("Workspace".to_string(), 3);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: true,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);

        // The generated TOML should be parseable as a SollConfig
        let parsed = SollConfig::from_toml(&toml);
        assert!(
            parsed.is_ok(),
            "Generated TOML should be valid: {:?}",
            parsed
        );

        let config = parsed.unwrap();
        assert!(config.resolve.file_relative);
        assert!(config.resolve.workspaces);
        assert!(config.analysis.barrels);
    }

    #[test]
    fn rust_reducer_wins_detect_rust_plugin() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("Rust".to_string(), 15);

        let mut detected_plugins = HashSet::new();
        detected_plugins.insert("rust".to_string());

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("[plugins]"));
        assert!(toml.contains("rust = true"));
        // Plugins not detected should be false
        assert!(toml.contains("kotlin = false"));
        assert!(toml.contains("jest = false"));
    }

    #[test]
    fn vitest_alias_wins_detect_vitest_plugin() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("VitestAlias".to_string(), 8);

        let mut detected_plugins = HashSet::new();
        detected_plugins.insert("vitest".to_string());

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("[plugins]"));
        assert!(toml.contains("vitest = true"));
        assert!(toml.contains("# VitestAlias resolved 8 specifier(s)"));
    }

    #[test]
    fn no_plugins_detected_omits_plugins_section() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);
        assert!(!toml.contains("[plugins]"));
    }

    #[test]
    fn plugin_recommendation_produces_valid_toml() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("Rust".to_string(), 20);
        reducer_wins.insert("FileRelative".to_string(), 10);

        let mut detected_plugins = HashSet::new();
        detected_plugins.insert("rust".to_string());

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);

        // The generated TOML with a [plugins] section should still parse.
        let parsed = SollConfig::from_toml(&toml);
        assert!(
            parsed.is_ok(),
            "Generated TOML with [plugins] section should be valid: {:?}",
            parsed
        );

        let config = parsed.unwrap();
        assert!(config.resolve.file_relative);
        assert!(config.plugins.plugins.contains_key("rust"));
        assert!(config.plugins.plugins["rust"].is_enabled());
    }

    const BUILDS: usize = 40;

    fn evidence_lines(toml: &str) -> Vec<String> {
        toml.lines()
            .filter(|line| line.starts_with("# ") && line.contains("resolved"))
            .map(str::to_owned)
            .collect()
    }

    fn recommendation_with_two_file_relative_reducers() -> String {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("FileRelative".to_string(), 10);
        reducer_wins.insert("ExtensionProbe".to_string(), 4);
        reducer_wins.insert("Workspace".to_string(), 2);
        reducer_wins.insert("Rust".to_string(), 3);

        let mut detected_plugins = HashSet::new();
        detected_plugins.insert("rust".to_string());

        generate_toml_recommendation(&DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        })
    }

    #[test]
    fn evidence_lines_have_the_same_order_in_every_build() {
        let first = evidence_lines(&recommendation_with_two_file_relative_reducers());

        assert_eq!(
            first,
            [
                "# ExtensionProbe resolved 4 specifier(s)",
                "# FileRelative resolved 10 specifier(s)",
                "# Workspace resolved 2 specifier(s)",
                "# Rust resolved 3 specifier(s)",
            ]
        );
        for _ in 0..BUILDS {
            let next = evidence_lines(&recommendation_with_two_file_relative_reducers());
            assert_eq!(first, next, "the evidence order differs between two builds");
        }
    }

    #[test]
    fn measured_contribution_enables_plugin_with_count_comment() {
        let mut plugin_contributions = BTreeMap::new();
        plugin_contributions.insert("dynamic-imports".to_string(), 3);
        plugin_contributions.insert("jest".to_string(), 0);
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
            detected_plugins: HashSet::new(),
            plugin_contributions,
        };

        let toml = generate_toml_recommendation(&result);

        assert!(toml.contains(
            "# dynamic-imports adds 3 edge(s), annotation(s) or package(s)\ndynamic-imports = true"
        ));
        assert!(toml.contains("\njest = false"));
    }

    #[test]
    fn measured_contribution_keeps_specifier_evidence_of_the_same_plugin() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("VitestAlias".to_string(), 2);
        let mut detected_plugins = HashSet::new();
        detected_plugins.insert("vitest".to_string());
        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
            detected_plugins,
            plugin_contributions: BTreeMap::new(),
        };

        let toml = generate_toml_recommendation(&result);

        assert!(toml.contains("# VitestAlias resolved 2 specifier(s)\nvitest = true"));
        assert!(toml.contains("\njest = false"));
    }
}
