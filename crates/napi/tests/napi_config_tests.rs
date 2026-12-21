//! Tests for SollConfig threading through NAPI bindings.

#[cfg(test)]
mod napi_config {
    use soll_core::config::SollConfig;
    use soll_core::vfs::MemoryFs;
    use soll_napi::conversions::{JsGraphOptions, JsResolveConfig, JsSollConfig};
    use soll_napi::graph_api::{BuildGraphInput, SollInner};

    #[test]
    fn the_tsconfig_paths_option_is_accepted_and_has_no_effect() {
        let js = JsSollConfig {
            resolve: Some(JsResolveConfig {
                file_relative: None,
                tsconfig_paths: Some(true),
                workspaces: None,
                package_manager: None,
                package_imports: None,
            }),
            analysis: None,
        };

        assert_eq!(SollConfig::from(js), SollConfig::default());
    }

    #[test]
    fn build_graph_with_default_config() {
        let mut fs = MemoryFs::new();
        fs.add_file("project/index.ts", "export const x = 1;");

        let input = BuildGraphInput {
            root: "project".to_string(),
            files: vec!["project/index.ts".to_string()],
            base_ref: None,
            config: None,
        };

        let (_inner, result) = SollInner::build(input, &fs).expect("the graph builds");
        assert_eq!(result.file_count, 1);
    }

    #[test]
    fn build_graph_with_core_only_config() {
        let mut fs = MemoryFs::new();
        fs.add_file("project/a.ts", "export const a = 1;");
        fs.add_file("project/b.ts", "import { a } from './a';");

        let input = BuildGraphInput {
            root: "project".to_string(),
            files: vec!["project/a.ts".to_string(), "project/b.ts".to_string()],
            base_ref: None,
            config: Some(SollConfig::core_only()),
        };

        let (_inner, result) = SollInner::build(input, &fs).expect("the graph builds");
        assert_eq!(result.file_count, 2);
        // With core_only, ./a is a relative specifier that ExactMatch won't resolve
        // (it strips ./ and looks for "a" in file_set, which has "a.ts")
        // The import should go through as unresolved since no file_relative reducer
    }

    #[test]
    fn build_graph_with_explicit_config() {
        let mut fs = MemoryFs::new();
        fs.add_file("project/a.ts", "export const a = 1;");
        fs.add_file("project/b.ts", "import { a } from './a';");

        let config = SollConfig {
            resolve: soll_core::config::ResolveConfig {
                file_relative: true,
                workspaces: false,
                package_manager: false,
                package_imports: false,
            },
            analysis: soll_core::config::AnalysisConfig {
                barrels: false,
                rust_test_filters: false,
                bundler: false,
                browser_test: false,
            },
            cache: soll_core::config::CacheConfig::default(),
            plugins: soll_core::plugin_config::PluginConfig::default(),
            affected: soll_core::config::AffectedConfig::default(),
        };

        let input = BuildGraphInput {
            root: "project".to_string(),
            files: vec!["project/a.ts".to_string(), "project/b.ts".to_string()],
            base_ref: None,
            config: Some(config),
        };

        let (_inner, result) = SollInner::build(input, &fs).expect("the graph builds");
        assert_eq!(result.file_count, 2);
    }

    #[test]
    fn build_graph_none_config_loads_default() {
        let fs = MemoryFs::new();

        let input = BuildGraphInput {
            root: "project".to_string(),
            files: vec![],
            base_ref: None,
            config: None,
        };

        let (_inner, result) = SollInner::build(input, &fs).expect("the graph builds");
        // Empty file list should produce empty graph regardless of config
        assert_eq!(result.file_count, 0);
    }

    #[test]
    fn js_graph_options_has_config_field() {
        // Verify the JsGraphOptions type compiles with the optional config field
        let _opts = JsGraphOptions {
            root: "project".to_string(),
            include: vec![],
            config: None,
            enable: None,
        };
    }
}
