//! Tests for CLI config merging: --provision, --collector, --core-only flags.

#[cfg(test)]
mod cli_config {
    use soll_core::config::{SollConfig, KNOWN_COLLECTORS, KNOWN_PROVISIONS};

    #[test]
    fn core_only_disables_all_provisions() {
        let config = SollConfig::core_only();
        assert!(!config.resolve.file_relative);
        assert!(!config.resolve.tsconfig_paths);
        assert!(!config.resolve.workspaces);
        assert!(!config.resolve.package_manager);
        assert!(!config.analysis.barrels);
        assert!(!config.analysis.bundler);
        assert!(!config.analysis.browser_test);
    }

    #[test]
    fn all_provisions_enables_everything() {
        let config = SollConfig::all_provisions();
        assert!(config.resolve.file_relative);
        assert!(config.resolve.tsconfig_paths);
        assert!(config.resolve.workspaces);
        assert!(config.resolve.package_manager);
        assert!(config.analysis.barrels);
        assert!(config.analysis.bundler);
        assert!(config.analysis.browser_test);
    }

    #[test]
    fn enable_provision_sets_correct_field() {
        let mut config = SollConfig::core_only();
        config.enable_provision("file-relative").unwrap();
        assert!(config.resolve.file_relative);
        assert!(!config.resolve.tsconfig_paths);
    }

    #[test]
    fn enable_provision_unknown_returns_error() {
        let mut config = SollConfig::core_only();
        let result = config.enable_provision("nonexistent");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("unknown provision"));
        assert!(err.contains("nonexistent"));
    }

    #[test]
    fn known_provisions_list_is_complete() {
        for name in KNOWN_PROVISIONS {
            let mut config = SollConfig::core_only();
            config.enable_provision(name).unwrap_or_else(|e| {
                panic!("known provision '{name}' should be valid: {e}");
            });
        }
    }

    #[test]
    fn known_collectors_list_matches_registry() {
        assert!(KNOWN_COLLECTORS.contains(&"jest-mock"));
        assert!(KNOWN_COLLECTORS.contains(&"dynamic-require"));
        assert!(KNOWN_COLLECTORS.contains(&"react-lazy"));
    }

    #[test]
    fn merge_provision_flags_onto_loaded_config() {
        let mut config = SollConfig::default();
        assert!(!config.resolve.tsconfig_paths);
        config.enable_provision("tsconfig-paths").unwrap();
        assert!(config.resolve.tsconfig_paths);
        assert!(config.resolve.file_relative);
    }

    #[test]
    fn core_only_overrides_provision_flags() {
        let config = SollConfig::core_only();
        assert!(!config.resolve.file_relative);
        assert!(!config.resolve.workspaces);
    }

    #[test]
    fn enable_all_provisions_one_by_one() {
        let mut config = SollConfig::core_only();
        for name in KNOWN_PROVISIONS {
            config.enable_provision(name).unwrap();
        }
        assert!(config.resolve.file_relative);
        assert!(config.resolve.tsconfig_paths);
        assert!(config.resolve.workspaces);
        assert!(config.resolve.package_manager);
        assert!(config.analysis.barrels);
        assert!(config.analysis.bundler);
        assert!(config.analysis.browser_test);
    }
}

/// Tests for the `soll config` subcommand output types.
#[cfg(test)]
mod cli_config_command {
    use soll_cli::output::{AnalysisData, CliResponse, ConfigData, ResolveData, Timing};
    use soll_core::config::SollConfig;

    #[test]
    fn config_data_serializes_to_expected_json_shape() {
        let config = SollConfig::default();

        let data = ConfigData {
            config_file: None,
            resolve: ResolveData {
                file_relative: config.resolve.file_relative,
                tsconfig_paths: config.resolve.tsconfig_paths,
                workspaces: config.resolve.workspaces,
                package_manager: config.resolve.package_manager,
                package_imports: config.resolve.package_imports,
            },
            analysis: AnalysisData {
                barrels: config.analysis.barrels,
                bundler: config.analysis.bundler,
                browser_test: config.analysis.browser_test,
            },
        };

        let response = CliResponse::ok(data, vec![], Timing::default());
        let json = serde_json::to_value(&response).unwrap();

        assert_eq!(json["ok"], true);
        assert!(json["data"]["resolve"]["fileRelative"].is_boolean());
        assert!(json["data"]["resolve"]["tsconfigPaths"].is_boolean());
        assert!(json["data"]["resolve"]["workspaces"].is_boolean());
        assert!(json["data"]["resolve"]["packageManager"].is_boolean());
        assert!(json["data"]["resolve"]["packageImports"].is_boolean());
        assert!(json["data"]["analysis"]["barrels"].is_boolean());
        assert!(json["data"]["analysis"]["bundler"].is_boolean());
        assert!(json["data"]["analysis"]["browserTest"].is_boolean());
        assert!(json["data"]["configFile"].is_null());
    }

    #[test]
    fn config_data_with_config_file_path() {
        let data = ConfigData {
            config_file: Some("/project/soll.toml".to_string()),
            resolve: ResolveData {
                file_relative: true,
                tsconfig_paths: false,
                workspaces: true,
                package_manager: false,
                package_imports: true,
            },
            analysis: AnalysisData {
                barrels: true,
                bundler: false,
                browser_test: false,
            },
        };

        let response = CliResponse::ok(data, vec![], Timing::default());
        let json = serde_json::to_value(&response).unwrap();

        assert_eq!(json["data"]["configFile"], "/project/soll.toml");
    }

    #[test]
    fn config_data_core_only_all_false() {
        let config = SollConfig::core_only();

        let data = ConfigData {
            config_file: None,
            resolve: ResolveData {
                file_relative: config.resolve.file_relative,
                tsconfig_paths: config.resolve.tsconfig_paths,
                workspaces: config.resolve.workspaces,
                package_manager: config.resolve.package_manager,
                package_imports: config.resolve.package_imports,
            },
            analysis: AnalysisData {
                barrels: config.analysis.barrels,
                bundler: config.analysis.bundler,
                browser_test: config.analysis.browser_test,
            },
        };

        let json = serde_json::to_value(&data).unwrap();
        assert_eq!(json["resolve"]["fileRelative"], false);
        assert_eq!(json["resolve"]["tsconfigPaths"], false);
        assert_eq!(json["resolve"]["workspaces"], false);
        assert_eq!(json["resolve"]["packageManager"], false);
        assert_eq!(json["resolve"]["packageImports"], false);
        assert_eq!(json["analysis"]["barrels"], false);
        assert_eq!(json["analysis"]["bundler"], false);
        assert_eq!(json["analysis"]["browserTest"], false);
    }
}
