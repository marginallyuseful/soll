//! Tests for FilescopeConfig threading through NAPI bindings.

#[cfg(test)]
mod napi_config {
    use filescope_core::config::FilescopeConfig;
    use filescope_core::vfs::MemoryFs;
    use filescope_napi::conversions::JsGraphOptions;
    use filescope_napi::graph_api::{BuildGraphInput, FileScopeInner};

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

        let (_inner, result) = FileScopeInner::build(input, &fs);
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
            config: Some(FilescopeConfig::core_only()),
        };

        let (_inner, result) = FileScopeInner::build(input, &fs);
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

        let config = FilescopeConfig {
            resolve: filescope_core::config::ResolveConfig {
                file_relative: true,
                tsconfig_paths: false,
                workspaces: false,
                package_manager: false,
            },
            analysis: filescope_core::config::AnalysisConfig {
                barrels: false,
                rust_test_filters: false,
            },
        };

        let input = BuildGraphInput {
            root: "project".to_string(),
            files: vec!["project/a.ts".to_string(), "project/b.ts".to_string()],
            base_ref: None,
            config: Some(config),
        };

        let (_inner, result) = FileScopeInner::build(input, &fs);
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

        let (_inner, result) = FileScopeInner::build(input, &fs);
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
        };
    }
}
