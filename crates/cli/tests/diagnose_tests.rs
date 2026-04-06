//! Tests for the `filescope diagnose` command.

#[cfg(test)]
mod diagnose {
    use filescope_cli::diagnose::{generate_toml_recommendation, DiagnoseResult};
    use filescope_core::config::FilescopeConfig;
    use std::collections::HashMap;

    #[test]
    fn empty_attribution_recommends_core_only() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
        };

        let toml = generate_toml_recommendation(&result);
        // Should have all resolve fields false (core only needs no provisions)
        assert!(toml.contains("[resolve]"));
        assert!(toml.contains("file-relative = false"));
        assert!(toml.contains("workspaces = false"));
    }

    #[test]
    fn file_relative_wins_enables_file_relative() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("FileRelative".to_string(), 5);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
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
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("workspaces = true"));
    }

    #[test]
    fn tsconfig_wins_enables_tsconfig_paths() {
        let mut reducer_wins = HashMap::new();
        reducer_wins.insert("TsconfigPaths".to_string(), 1);

        let result = DiagnoseResult {
            reducer_wins,
            has_barrel_annotations: false,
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
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("package-manager = true"));
    }

    #[test]
    fn barrel_annotations_enable_barrels() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: true,
        };

        let toml = generate_toml_recommendation(&result);
        assert!(toml.contains("barrels = true"));
    }

    #[test]
    fn no_barrel_annotations_disables_barrels() {
        let result = DiagnoseResult {
            reducer_wins: HashMap::new(),
            has_barrel_annotations: false,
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
        };

        let toml = generate_toml_recommendation(&result);

        // The generated TOML should be parseable as a FilescopeConfig
        let parsed = FilescopeConfig::from_toml(&toml);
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
}
