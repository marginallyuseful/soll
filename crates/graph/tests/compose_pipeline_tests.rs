//! Tests for config-driven pipeline composition.

mod compose_pipeline {
    use std::path::Path;

    use soll_core::config::SollConfig;
    use soll_core::{MemoryFs, WorkspaceTopology};
    use soll_graph::compose::{compose_pipeline, PluginReducers};
    use soll_graph::facts_pipeline::{
        BuildTiming, FactsPipelineBuilder, GraphBuildResult, PipelineInput,
    };
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::traits::SpecifierReducer;
    use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};

    #[test]
    fn default_config_includes_extension_probe() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExtensionProbe"),
            "default config should include ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn default_config_includes_workspace() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("Workspace"),
            "default config should include Workspace: {debug}"
        );
    }

    #[test]
    fn default_config_includes_barrel_classifier() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("BarrelClassifier"),
            "default config should include BarrelClassifier: {debug}"
        );
    }

    #[test]
    fn file_relative_false_excludes_extension_probe() {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("ExtensionProbe"),
            "file_relative=false should exclude ExtensionProbe: {debug}"
        );
    }

    #[test]
    fn workspaces_false_excludes_workspace() {
        let mut cfg = SollConfig::default();
        cfg.resolve.workspaces = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("Workspace"),
            "workspaces=false should exclude Workspace: {debug}"
        );
    }

    #[test]
    fn barrels_false_excludes_barrel_classifier() {
        let mut cfg = SollConfig::default();
        cfg.analysis.barrels = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            !debug.contains("BarrelClassifier"),
            "barrels=false should exclude BarrelClassifier: {debug}"
        );
    }

    #[test]
    fn all_disabled_only_has_exact_match_and_external_fallback() {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;
        cfg.analysis.barrels = false;
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let debug = format!("{:?}", pipeline);
        assert!(
            debug.contains("ExactMatch"),
            "all disabled should still have ExactMatch"
        );
        assert!(
            debug.contains("ExternalFallback"),
            "ExternalFallback is always present so genuine externals still classify"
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

    fn specifier_names(cfg: &SollConfig) -> Vec<String> {
        compose_pipeline(cfg, PluginReducers::empty())
            .specifier_reducer_names()
            .map(str::to_owned)
            .collect()
    }

    fn all_resolve_provisions_off() -> SollConfig {
        let mut cfg = SollConfig::default();
        cfg.resolve.file_relative = false;
        cfg.resolve.workspaces = false;
        cfg.resolve.package_manager = false;
        cfg.resolve.package_imports = false;
        cfg.resolve.tsconfig_paths = false;
        cfg
    }

    #[test]
    fn default_config_runs_ts_replay_right_after_exact_match() {
        let names = specifier_names(&SollConfig::default());
        let exact = names.iter().position(|n| n == "ExactMatch").unwrap();
        assert_eq!(
            names.get(exact + 1).map(String::as_str),
            Some("TsReplay"),
            "{names:?}"
        );
    }

    #[test]
    fn ts_replay_runs_when_each_resolve_provision_is_off() {
        let names = specifier_names(&all_resolve_provisions_off());
        assert!(names.iter().any(|n| n == "TsReplay"), "{names:?}");
    }

    #[test]
    fn ts_replay_runs_in_the_core_only_config() {
        let names = specifier_names(&SollConfig::core_only());
        assert!(names.iter().any(|n| n == "TsReplay"), "{names:?}");
    }

    #[test]
    fn graph_reducers_that_follow_the_replay_run_in_each_config() {
        for cfg in [
            SollConfig::default(),
            all_resolve_provisions_off(),
            SollConfig::core_only(),
        ] {
            let debug = format!("{:?}", compose_pipeline(&cfg, PluginReducers::empty()));
            assert!(debug.contains("PackageNode"), "{debug}");
            assert!(debug.contains("TsconfigDep"), "{debug}");
        }
    }

    #[derive(Debug)]
    struct LateAliasStub;

    impl SpecifierReducer for LateAliasStub {
        fn name(&self) -> &str {
            "LateAliasStub"
        }

        fn resolve_specifier(
            &self,
            specifier: &str,
            _from_file: &Path,
            _ctx: &mut ReducerContext<'_>,
        ) -> SpecifierResolution {
            if specifier == "acme.util" {
                SpecifierResolution::External {
                    package_name: "alias-target".to_string(),
                }
            } else {
                SpecifierResolution::Skip
            }
        }
    }

    const LOCKFILE: &str = "lockfileVersion: '9.0'\n\npackages:\n\n  acme.util@1.0.0:\n    resolution: {integrity: sha512-acme==}\n\nsnapshots:\n\n  acme.util@1.0.0: {}\n";

    fn build_with_late_alias(sources: &[(&str, &str)]) -> (GraphBuildResult, BuildTiming) {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/pnpm-lock.yaml", LOCKFILE);
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        for (path, content) in sources {
            fs.add_file(&format!("/p/{path}"), content);
            files.push(format!("/p/{path}").into());
        }
        let mut cfg = SollConfig::default();
        cfg.resolve.package_manager = true;
        let reducers = PluginReducers {
            early_specifier_reducers: vec![],
            late_specifier_reducers: vec![Box::new(LateAliasStub)],
            graph_reducers: vec![],
            enrichment_reducers: vec![],
        };
        let topology = WorkspaceTopology::empty();
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        FactsPipelineBuilder::new()
            .with_pipeline(compose_pipeline(&cfg, reducers))
            .build(&input, &mut ReducerCache::new())
    }

    fn importers_of_externals_with_late_alias(
        sources: &[(&str, &str)],
    ) -> Vec<(&'static str, Vec<String>)> {
        let (result, _timing) = build_with_late_alias(sources);
        ["acme.util", "alias-target"]
            .into_iter()
            .map(|package| {
                let ids = result.graph.files_importing_external(package);
                let mut paths: Vec<String> = result
                    .graph
                    .nodes_by_path()
                    .filter(|n| ids.contains(&n.file_id))
                    .map(|n| n.path.as_str().to_owned())
                    .collect();
                paths.sort();
                (package, paths)
            })
            .collect()
    }

    #[test]
    fn a_split_late_reducer_has_one_timing_row() {
        let (_result, timing) = build_with_late_alias(&[
            (
                "src/app.ts",
                "import _ from \"acme.util\";\nexport const a = _;\n",
            ),
            ("src/Job.kt", "package acme\nimport acme.util\n"),
        ]);

        let rows = timing
            .pipeline
            .specifier_reducers
            .iter()
            .filter(|(name, _)| name == "LateAliasStub")
            .count();
        assert_eq!(rows, 1);
    }

    #[test]
    fn late_reducer_does_not_beat_package_manager_for_a_non_script_importer() {
        let importers = importers_of_externals_with_late_alias(&[(
            "src/Job.kt",
            "package acme\nimport acme.util\n",
        )]);

        assert_eq!(
            importers,
            vec![
                ("acme.util", vec!["src/Job.kt".to_string()]),
                ("alias-target", vec![]),
            ]
        );
    }

    #[test]
    fn late_reducer_beats_the_ts_replay_for_a_script_importer() {
        let importers = importers_of_externals_with_late_alias(&[(
            "src/app.ts",
            "import _ from \"acme.util\";\nexport const a = _;\n",
        )]);

        assert_eq!(
            importers,
            vec![
                ("acme.util", vec![]),
                ("alias-target", vec!["src/app.ts".to_string()]),
            ]
        );
    }

    #[test]
    fn script_and_non_script_importers_of_one_directory_resolve_apart() {
        let importers = importers_of_externals_with_late_alias(&[
            (
                "src/app.ts",
                "import _ from \"acme.util\";\nexport const a = _;\n",
            ),
            ("src/Job.kt", "package acme\nimport acme.util\n"),
        ]);

        assert_eq!(
            importers,
            vec![
                ("acme.util", vec!["src/Job.kt".to_string()]),
                ("alias-target", vec!["src/app.ts".to_string()]),
            ]
        );
    }

    #[test]
    fn external_fallback_is_always_appended() {
        let cfg = SollConfig::default();
        let pipeline = compose_pipeline(&cfg, PluginReducers::empty());
        let names: Vec<&str> = pipeline.specifier_reducer_names().collect();
        assert_eq!(
            names.last().copied(),
            Some("ExternalFallback"),
            "ExternalFallback must be the last specifier reducer: {names:?}"
        );
    }

    /// End-to-end repro of the bug fixed by the ExternalFallbackReducer split:
    /// with `workspaces=true` and `tsconfig_paths=true`, a bare specifier that
    /// matches a tsconfig `paths` alias must resolve to the aliased source file
    /// instead of being shadowed as External by WorkspaceReducer.
    ///
    /// Before the fix, WorkspaceReducer returned External for any non-workspace
    /// bare specifier, short-circuiting the chain before TsconfigPathsReducer
    /// ever ran. The repro is the one documented in the brief: `import "@/utils"`
    /// in `src/entry.ts` should resolve to `src/utils/index.ts`.
    #[test]
    fn tsconfig_paths_resolves_with_workspaces_enabled() {
        let mut fs = MemoryFs::new();
        fs.add_file(
            "/p/tsconfig.json",
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["./src/*"] } } }"#,
        );
        fs.add_file("/p/src/entry.ts", r#"import { a } from "@/utils";"#);
        fs.add_file("/p/src/utils/index.ts", "export const a = 1;");

        let mut cfg = SollConfig::default();
        // Defaults: workspaces=true, file_relative=true, package_imports=true,
        // barrels=true. tsconfig_paths defaults to false — enable it for the repro.
        cfg.resolve.tsconfig_paths = true;

        let topology = WorkspaceTopology::empty();
        let files = vec!["/p/src/entry.ts".into(), "/p/src/utils/index.ts".into()];
        let input = PipelineInput {
            files: &files,
            root: Path::new("/p"),
            topology: &topology,
            vfs: &fs,
            file_set: None,
            extension_index: None,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(cfg)
            .build(&input, &mut ReducerCache::new());

        let entry = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str() == "src/entry.ts")
            .expect("entry node must exist");
        let utils = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str() == "src/utils/index.ts")
            .expect("utils node must exist");

        let edges_to_utils: Vec<_> = result
            .graph
            .imports(entry.file_id)
            .filter(|e| e.to == utils.file_id)
            .collect();
        assert_eq!(
            edges_to_utils.len(),
            1,
            "expected exactly one resolved edge from entry.ts to src/utils/index.ts via the @/* paths alias; \
             saw imports={:?}, externals={:?}",
            result.graph.imports(entry.file_id).collect::<Vec<_>>(),
            result
                .graph
                .external_nodes_iter()
                .map(|(name, _)| name.to_owned())
                .collect::<Vec<_>>(),
        );

        // And the alias must NOT have been classified as external — that was
        // the original bug symptom.
        assert!(
            result
                .graph
                .external_nodes_iter()
                .all(|(name, _)| name != "@/utils"),
            "@/utils must not appear as an external node when the paths alias resolves"
        );
    }
}

mod input_snapshots {
    use soll_core::config::SollConfig;
    use soll_graph::compose::{compose_pipeline, PluginReducers};
    use soll_graph::reducer::traits::GraphReducer;
    use soll_graph::reducer::types::ReducerContext;
    use soll_store::plugin_store::{BROWSER_TEST_SNAPSHOT, BUNDLER_SNAPSHOT};

    #[derive(Debug)]
    struct DeclaringReducer;

    impl GraphReducer for DeclaringReducer {
        fn name(&self) -> &str {
            "Declaring"
        }

        fn input_snapshots(&self) -> &'static [&'static str] {
            &["custom"]
        }

        fn reduce(&self, _ctx: &mut ReducerContext<'_>) {}
    }

    fn plugin_reducers_with_declaring() -> PluginReducers {
        let mut reducers = PluginReducers::empty();
        reducers.graph_reducers.push(Box::new(DeclaringReducer));
        reducers
    }

    #[test]
    fn default_config_declares_no_snapshot() {
        let pipeline = compose_pipeline(&SollConfig::default(), PluginReducers::empty());
        assert!(pipeline.input_snapshots().is_empty());
    }

    #[test]
    fn bundler_and_browser_test_declare_their_snapshots() {
        let mut config = SollConfig::default();
        config.analysis.bundler = true;
        config.analysis.browser_test = true;
        let pipeline = compose_pipeline(&config, PluginReducers::empty());
        assert_eq!(
            pipeline.input_snapshots(),
            vec![BUNDLER_SNAPSHOT, BROWSER_TEST_SNAPSHOT]
        );
    }

    #[test]
    fn a_disabled_reducer_declares_nothing() {
        let mut config = SollConfig::default();
        config.analysis.bundler = true;
        config.analysis.browser_test = false;
        let pipeline = compose_pipeline(&config, PluginReducers::empty());
        assert_eq!(pipeline.input_snapshots(), vec![BUNDLER_SNAPSHOT]);
    }

    #[test]
    fn a_plugin_graph_reducer_declares_its_snapshot() {
        let pipeline = compose_pipeline(&SollConfig::default(), plugin_reducers_with_declaring());
        assert_eq!(pipeline.input_snapshots(), vec!["custom"]);
    }

    #[test]
    fn a_snapshot_declared_twice_is_listed_once() {
        let mut reducers = plugin_reducers_with_declaring();
        reducers.graph_reducers.push(Box::new(DeclaringReducer));
        let pipeline = compose_pipeline(&SollConfig::default(), reducers);
        assert_eq!(pipeline.input_snapshots(), vec!["custom"]);
    }
}
