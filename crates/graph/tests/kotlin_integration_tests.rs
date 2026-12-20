//! Integration tests for Kotlin file support in the graph pipeline.
//!
//! Verifies that `.kt` files are parsed, resolved, and included in the
//! import graph with correct nodes, edges, and affected-set computation.

use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::affected::AffectedSet;
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::builtins::kotlin::KotlinReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;

/// Builds a [`PluginReducers`] containing only the Kotlin specifier reducer.
fn kotlin_plugin_reducers() -> PluginReducers {
    PluginReducers {
        early_specifier_reducers: vec![Box::new(KotlinReducer::new())],
        late_specifier_reducers: vec![],
        graph_reducers: vec![],
        enrichment_reducers: vec![],
    }
}

/// Builds a small Kotlin project on a MemoryFs using conventional layout.
fn build_kotlin_project() -> soll_graph::facts_pipeline::GraphBuildResult {
    let mut fs = MemoryFs::new();

    // Conventional Kotlin source root: src/main/kotlin/
    fs.add_file(
        "/p/src/main/kotlin/com/example/StringHelper.kt",
        "package com.example\n\nclass StringHelper {\n    fun format(s: String): String = s\n}\n",
    );
    fs.add_file(
        "/p/src/main/kotlin/com/example/Logger.kt",
        "package com.example\nimport com.example.StringHelper\n\nclass Logger {\n    fun log(msg: String) {}\n}\n",
    );
    fs.add_file(
        "/p/src/main/kotlin/com/example/App.kt",
        "package com.example\nimport com.example.Logger\nimport com.example.StringHelper\n\nfun main() {}\n",
    );
    fs.add_file(
        "/p/src/main/kotlin/com/example/Standalone.kt",
        "package com.example\n\nclass Standalone {}\n",
    );

    let topology = WorkspaceTopology::empty();
    let files: Vec<std::path::PathBuf> = vec![
        "/p/src/main/kotlin/com/example/StringHelper.kt".into(),
        "/p/src/main/kotlin/com/example/Logger.kt".into(),
        "/p/src/main/kotlin/com/example/App.kt".into(),
        "/p/src/main/kotlin/com/example/Standalone.kt".into(),
    ];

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
        .with_pipeline(compose_pipeline(
            &SollConfig::default(),
            kotlin_plugin_reducers(),
        ))
        .build(&input, &mut ReducerCache::new());

    result
}

mod kotlin_integration {
    use super::*;

    // --- Node tests ---

    #[test]
    fn nodes_exist_for_all_kt_files() {
        let result = build_kotlin_project();
        assert_eq!(
            result.graph.node_count(),
            4,
            "expected 4 nodes (one per .kt file)"
        );
    }

    #[test]
    fn node_paths_are_root_relative() {
        let result = build_kotlin_project();
        let paths: Vec<&str> = result
            .graph
            .nodes_by_path()
            .map(|n| n.path.as_str())
            .collect();

        assert!(paths.contains(&"src/main/kotlin/com/example/StringHelper.kt"));
        assert!(paths.contains(&"src/main/kotlin/com/example/Logger.kt"));
        assert!(paths.contains(&"src/main/kotlin/com/example/App.kt"));
        assert!(paths.contains(&"src/main/kotlin/com/example/Standalone.kt"));
    }

    // --- Edge tests ---

    #[test]
    fn edges_exist_for_import_relationships() {
        let result = build_kotlin_project();
        // Logger → StringHelper, App → Logger, App → StringHelper = at least 3 edges
        assert!(
            result.graph.edge_count() >= 3,
            "expected at least 3 edges, got {}",
            result.graph.edge_count()
        );
    }

    #[test]
    fn standalone_has_no_outgoing_edges() {
        let result = build_kotlin_project();
        let standalone_id = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("Standalone.kt"))
            .map(|n| n.file_id)
            .expect("Standalone.kt node must exist");

        assert!(
            result.graph.has_no_imports(standalone_id),
            "Standalone.kt should have no outgoing edges"
        );
    }

    // --- Affected-set tests ---

    #[test]
    fn change_leaf_affects_dependents() {
        let result = build_kotlin_project();
        let string_helper_id = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("StringHelper.kt"))
            .map(|n| n.file_id)
            .expect("StringHelper.kt must be in the graph");

        let affected =
            AffectedSet::compute(&[string_helper_id], &result.graph, SelectionTask::default());

        assert!(affected.is_affected(string_helper_id));

        let logger_id = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("Logger.kt"))
            .map(|n| n.file_id)
            .expect("Logger.kt must be in the graph");
        let app_id = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("App.kt"))
            .map(|n| n.file_id)
            .expect("App.kt must be in the graph");

        assert!(
            affected.is_affected(logger_id),
            "Logger imports StringHelper"
        );
        assert!(affected.is_affected(app_id), "App imports StringHelper");
    }

    #[test]
    fn change_isolated_file_does_not_affect_others() {
        let result = build_kotlin_project();
        let standalone_id = result
            .graph
            .nodes_by_path()
            .find(|n| n.path.as_str().ends_with("Standalone.kt"))
            .map(|n| n.file_id)
            .expect("Standalone.kt must be in the graph");

        let affected =
            AffectedSet::compute(&[standalone_id], &result.graph, SelectionTask::default());
        assert_eq!(
            affected.all_files().len(),
            1,
            "only Standalone should be affected"
        );
    }

    // --- TS compatibility ---

    #[test]
    fn ts_files_still_work_alongside_kt_files() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/utils.ts", "export const x = 1;");
        fs.add_file("/p/src/app.ts", "import { x } from './utils';");
        fs.add_file(
            "/p/src/main/kotlin/com/example/MyClass.kt",
            "package com.example\nclass MyClass {}\n",
        );

        let topology = WorkspaceTopology::empty();
        let files: Vec<std::path::PathBuf> = vec![
            "/p/src/utils.ts".into(),
            "/p/src/app.ts".into(),
            "/p/src/main/kotlin/com/example/MyClass.kt".into(),
        ];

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
            .with_pipeline(compose_pipeline(
                &SollConfig::default(),
                kotlin_plugin_reducers(),
            ))
            .build(&input, &mut ReducerCache::new());

        assert_eq!(
            result.graph.node_count(),
            3,
            "expected 3 nodes (2 TS + 1 KT)"
        );
        assert!(
            result.graph.edge_count() >= 1,
            "app.ts → utils.ts edge must resolve"
        );
    }
}
