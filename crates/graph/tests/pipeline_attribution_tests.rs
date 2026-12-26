//! Tests for PipelineAttribution tracking in Pipeline::execute_with_attribution.

#[cfg(test)]
mod pipeline_attribution {
    use std::path::Path;

    use rustc_hash::FxHashSet;
    use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
    use soll_facts::collection::{collect_facts, CollectFactsContext};
    use soll_facts::custom::registry::FactCollectorRegistry;
    use soll_graph::base_build::BaseGraphBuilder;
    use soll_graph::reducer::builtins::exact_match::ExactMatchReducer;
    use soll_graph::reducer::builtins::file_relative::FileRelativeReducer;
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::pipeline::{Pipeline, PipelineAttribution};
    use soll_graph::reducer::types::ReducerContext;

    /// Builds facts + graph for the given files.
    fn setup(
        fs: &MemoryFs,
        files: &[&str],
    ) -> (
        soll_facts::types::FactsMap,
        soll_graph::types::ImportGraph,
        Interner,
        DiagnosticBag,
    ) {
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let registry = FactCollectorRegistry::new();
        let paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
        let ctx = CollectFactsContext {
            root: Path::new("/p"),
            vfs: fs,
            registry: &registry,
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (facts, _profile, _sub_timing) =
            collect_facts(&paths, &mut interner, &mut diag, &ctx, None);
        let graph = BaseGraphBuilder::build(&facts, &[], Path::new("/p"), &mut interner);
        (facts, graph, interner, diag)
    }

    #[test]
    fn attribution_default_is_empty() {
        let attr = PipelineAttribution::default();
        assert!(attr.specifier_wins.is_empty());
        assert!(attr.specifier_examples.is_empty());
    }

    #[test]
    fn attribution_new_is_empty() {
        let attr = PipelineAttribution::new();
        assert!(attr.specifier_wins.is_empty());
        assert!(attr.specifier_examples.is_empty());
    }

    #[test]
    fn attribution_record_stores_count_and_examples() {
        let mut attr = PipelineAttribution::new();
        attr.record("TestReducer", "from.ts", "specifier");
        assert_eq!(attr.specifier_wins["TestReducer"], 1);
        assert_eq!(attr.specifier_examples["TestReducer"].len(), 1);
    }

    #[test]
    fn attribution_caps_examples_at_three() {
        let mut attr = PipelineAttribution::new();
        for i in 0..5 {
            attr.record("TestReducer", &format!("file{i}.ts"), &format!("spec{i}"));
        }
        assert_eq!(attr.specifier_wins["TestReducer"], 5);
        assert!(attr.specifier_examples["TestReducer"].len() <= 3);
    }

    #[test]
    fn execute_with_attribution_records_exact_match_win() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/utils.ts", "export const x = 1;");
        // Import using a fully specified file-relative specifier (exact match: ./utils.ts)
        fs.add_file("/p/src/app.ts", "import { x } from './utils.ts';");

        let (facts, mut graph, mut interner, mut diag) =
            setup(&fs, &["/p/src/utils.ts", "/p/src/app.ts"]);

        let topology = WorkspaceTopology::empty();
        let mut file_set: FxHashSet<String> =
            FxHashSet::with_capacity_and_hasher(2, Default::default());
        file_set.insert("src/utils.ts".to_string());
        file_set.insert("src/app.ts".to_string());

        let pipeline = Pipeline::new().add_specifier_reducer(ExactMatchReducer::default());

        let mut cache = ReducerCache::new();
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &fs,
            root: Path::new("/p"),
            diagnostics: &mut diag,
            topology: &topology,
            file_set: Some(&file_set),
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        let (_timing, attribution) = pipeline.execute_with_attribution(&mut ctx, None);

        assert!(
            attribution.specifier_wins.contains_key("ExactMatch"),
            "ExactMatch should have recorded at least one win"
        );
        assert_eq!(attribution.specifier_wins["ExactMatch"], 1);
    }

    #[test]
    fn execute_with_attribution_tracks_multiple_reducers() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/utils.ts", "export const x = 1;");
        fs.add_file("/p/src/helpers.ts", "export const y = 2;");
        // Root-relative import (exact match) + file-relative import
        fs.add_file(
            "/p/src/app.ts",
            "import { x } from './utils.ts';\nimport { y } from '../src/helpers.ts';",
        );

        let (facts, mut graph, mut interner, mut diag) = setup(
            &fs,
            &["/p/src/utils.ts", "/p/src/helpers.ts", "/p/src/app.ts"],
        );

        let topology = WorkspaceTopology::empty();
        let mut file_set: FxHashSet<String> =
            FxHashSet::with_capacity_and_hasher(3, Default::default());
        file_set.insert("src/utils.ts".to_string());
        file_set.insert("src/helpers.ts".to_string());
        file_set.insert("src/app.ts".to_string());

        let pipeline = Pipeline::new()
            .add_specifier_reducer(ExactMatchReducer::default())
            .add_specifier_reducer(FileRelativeReducer);

        let mut cache = ReducerCache::new();
        let mut ctx = ReducerContext {
            graph: &mut graph,
            facts: &facts,
            interner: &mut interner,
            vfs: &fs,
            root: Path::new("/p"),
            diagnostics: &mut diag,
            topology: &topology,
            file_set: Some(&file_set),
            extension_index: None,
            config: None,
            reducer_cache: &mut cache,
        };

        let (_timing, attribution) = pipeline.execute_with_attribution(&mut ctx, None);

        // ExactMatch should handle "./utils.ts"
        assert!(
            attribution.specifier_wins.contains_key("ExactMatch"),
            "ExactMatch should have wins"
        );

        // FileRelative should handle "../src/helpers.ts"
        assert!(
            attribution.specifier_wins.contains_key("FileRelative"),
            "FileRelative should have wins"
        );
    }

    #[test]
    fn execute_with_attribution_produces_same_graph_as_execute() {
        let mut fs = MemoryFs::new();
        fs.add_file("/p/src/utils.ts", "export const x = 1;");
        fs.add_file("/p/src/app.ts", "import { x } from './utils.ts';");

        let (facts1, mut graph1, mut interner1, mut diag1) =
            setup(&fs, &["/p/src/utils.ts", "/p/src/app.ts"]);
        let (facts2, mut graph2, mut interner2, mut diag2) =
            setup(&fs, &["/p/src/utils.ts", "/p/src/app.ts"]);

        let topology = WorkspaceTopology::empty();

        let mut file_set1: FxHashSet<String> =
            FxHashSet::with_capacity_and_hasher(2, Default::default());
        file_set1.insert("src/utils.ts".to_string());
        file_set1.insert("src/app.ts".to_string());
        let mut file_set2: FxHashSet<String> =
            FxHashSet::with_capacity_and_hasher(2, Default::default());
        file_set2.insert("src/utils.ts".to_string());
        file_set2.insert("src/app.ts".to_string());

        let pipeline1 = Pipeline::new().add_specifier_reducer(ExactMatchReducer::default());
        let pipeline2 = Pipeline::new().add_specifier_reducer(ExactMatchReducer::default());

        let mut cache1 = ReducerCache::new();
        let mut ctx1 = ReducerContext {
            graph: &mut graph1,
            facts: &facts1,
            interner: &mut interner1,
            vfs: &fs,
            root: Path::new("/p"),
            diagnostics: &mut diag1,
            topology: &topology,
            file_set: Some(&file_set1),
            extension_index: None,
            config: None,
            reducer_cache: &mut cache1,
        };
        pipeline1.execute(&mut ctx1, None);

        let mut cache2 = ReducerCache::new();
        let mut ctx2 = ReducerContext {
            graph: &mut graph2,
            facts: &facts2,
            interner: &mut interner2,
            vfs: &fs,
            root: Path::new("/p"),
            diagnostics: &mut diag2,
            topology: &topology,
            file_set: Some(&file_set2),
            extension_index: None,
            config: None,
            reducer_cache: &mut cache2,
        };
        let (_timing, _attr) = pipeline2.execute_with_attribution(&mut ctx2, None);

        assert_eq!(
            graph1.edge_count(),
            graph2.edge_count(),
            "Both methods should produce the same number of edges"
        );
    }
}
