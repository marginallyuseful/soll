//! Tests for WorkspaceReducer.

mod workspace_reducer {
    use std::path::Path;

    use rustc_hash::FxHashSet;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner, MemoryFs};
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::builtins::workspace::WorkspaceReducer;
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::traits::SpecifierReducer;
    use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
    use soll_graph::types::ImportGraph;

    #[allow(clippy::too_many_arguments)]
    fn make_ctx<'a>(
        graph: &'a mut ImportGraph,
        facts: &'a FactsMap,
        interner: &'a mut Interner,
        vfs: &'a dyn soll_core::Vfs,
        root: &'a Path,
        diagnostics: &'a mut DiagnosticBag,
        topology: &'a WorkspaceTopology,
        file_set: Option<&'a FxHashSet<String>>,
        reducer_cache: &'a mut ReducerCache,
    ) -> ReducerContext<'a> {
        ReducerContext {
            graph,
            facts,
            interner,
            vfs,
            root,
            diagnostics,
            topology,
            file_set,
            extension_index: None,
            config: None,
            reducer_cache,
        }
    }

    /// Pinned by the bug fix: a bare specifier that doesn't match any workspace
    /// package must return `Skip`, not `External`. Returning `External` here
    /// would shadow downstream reducers (e.g. TsconfigPaths) when both are
    /// enabled. Final external classification is the ExternalFallbackReducer's
    /// job, applied at the tail of the pipeline.
    #[test]
    fn workspace_reducer_skips_unknown_bare_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        // Empty topology — no workspace packages defined.
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            None,
            &mut cache,
        );

        let reducer = WorkspaceReducer::new();
        let result = reducer.resolve_specifier("react", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "non-workspace bare specifier must Skip so later reducers (e.g. TsconfigPaths) can try"
        );
    }

    /// Relative specifiers belong to the file-relative reducers; WorkspaceReducer
    /// must always Skip them so the chain reaches FileRelative/ExtensionProbe.
    #[test]
    fn workspace_reducer_skips_relative_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            None,
            &mut cache,
        );

        let reducer = WorkspaceReducer::new();
        for spec in ["./foo", "../bar", "."] {
            let result =
                reducer.resolve_specifier(spec, Path::new("/project/src/app.ts"), &mut ctx);
            assert_eq!(
                result,
                SpecifierResolution::Skip,
                "relative specifier {spec:?} must Skip"
            );
        }
    }
}
