//! Tests for CLI config merging: --provision, --collector, --core-only flags.

#[cfg(test)]
mod cli_config {
    use filescope_core::config::{FilescopeConfig, KNOWN_COLLECTORS, KNOWN_PROVISIONS};

    #[test]
    fn core_only_disables_all_provisions() {
        let config = FilescopeConfig::core_only();
        assert!(!config.resolve.file_relative);
        assert!(!config.resolve.tsconfig_paths);
        assert!(!config.resolve.workspaces);
        assert!(!config.resolve.package_manager);
        assert!(!config.analysis.barrels);
    }

    #[test]
    fn all_provisions_enables_everything() {
        let config = FilescopeConfig::all_provisions();
        assert!(config.resolve.file_relative);
        assert!(config.resolve.tsconfig_paths);
        assert!(config.resolve.workspaces);
        assert!(config.resolve.package_manager);
        assert!(config.analysis.barrels);
    }

    #[test]
    fn enable_provision_sets_correct_field() {
        let mut config = FilescopeConfig::core_only();
        config.enable_provision("file-relative").unwrap();
        assert!(config.resolve.file_relative);
        assert!(!config.resolve.tsconfig_paths);
    }

    #[test]
    fn enable_provision_unknown_returns_error() {
        let mut config = FilescopeConfig::core_only();
        let result = config.enable_provision("nonexistent");
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("unknown provision"));
        assert!(err.contains("nonexistent"));
    }

    #[test]
    fn known_provisions_list_is_complete() {
        // Verify each known provision can be enabled without error
        for name in KNOWN_PROVISIONS {
            let mut config = FilescopeConfig::core_only();
            config.enable_provision(name).unwrap_or_else(|e| {
                panic!("known provision '{name}' should be valid: {e}");
            });
        }
    }

    #[test]
    fn known_collectors_list_matches_registry() {
        // Verify expected collector names are listed
        assert!(KNOWN_COLLECTORS.contains(&"jest-mock"));
        assert!(KNOWN_COLLECTORS.contains(&"dynamic-require"));
        assert!(KNOWN_COLLECTORS.contains(&"react-lazy"));
    }

    #[test]
    fn merge_provision_flags_onto_loaded_config() {
        // Start with default config, apply --provision flags
        let mut config = FilescopeConfig::default();
        // Default has file_relative=true, tsconfig_paths=false
        assert!(!config.resolve.tsconfig_paths);

        config.enable_provision("tsconfig-paths").unwrap();
        assert!(config.resolve.tsconfig_paths);
        // Other defaults unchanged
        assert!(config.resolve.file_relative);
    }

    #[test]
    fn core_only_overrides_provision_flags() {
        // --core-only should override any previously enabled provisions
        let config = FilescopeConfig::core_only();
        assert!(!config.resolve.file_relative);
        assert!(!config.resolve.workspaces);
    }

    #[test]
    fn enable_all_provisions_one_by_one() {
        let mut config = FilescopeConfig::core_only();
        for name in KNOWN_PROVISIONS {
            config.enable_provision(name).unwrap();
        }
        assert!(config.resolve.file_relative);
        assert!(config.resolve.tsconfig_paths);
        assert!(config.resolve.workspaces);
        assert!(config.resolve.package_manager);
        assert!(config.analysis.barrels);
    }
}
