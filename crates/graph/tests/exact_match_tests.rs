//! Tests for ExactMatchReducer::default().

mod exact_match {
    use std::path::Path;

    use rustc_hash::FxHashSet;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner, MemoryFs};
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::builtins::exact_match::ExactMatchReducer;
    use soll_graph::reducer::cache::ReducerCache;
    use soll_graph::reducer::traits::SpecifierReducer;
    use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
    use soll_graph::types::ImportGraph;

    /// Creates a ReducerContext with a file_set for testing.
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

    #[test]
    fn resolves_specifier_of_a_root_file_in_file_set() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("src/foo.ts".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result =
            reducer.resolve_specifier("./src/foo.ts", Path::new("irrelevant.ts"), &mut ctx);

        assert!(
            matches!(result, SpecifierResolution::Resolved { .. }),
            "should resolve root-relative specifier found in file_set, got: {:?}",
            result
        );
    }

    #[test]
    fn resolves_specifier_against_the_folder_of_the_importer() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("x.ts".to_string());
        file_set.insert("sub/x.ts".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("./x.ts", Path::new("sub/a.ts"), &mut ctx);

        let SpecifierResolution::Resolved { file_id } = result else {
            panic!("should resolve next to the importer, got: {result:?}");
        };
        assert_eq!(ctx.interner.resolve(file_id.0), "sub/x.ts");
    }

    #[test]
    fn skips_specifier_of_a_file_that_only_the_root_has() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("x.ts".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("./x.ts", Path::new("sub/a.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_non_relative_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("react".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("react", Path::new("src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_when_not_in_file_set() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("src/bar.ts".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("./src/foo.ts", Path::new("index.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_when_no_file_set() {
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

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("./src/foo.ts", Path::new("index.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn name_returns_exact_match() {
        let reducer = ExactMatchReducer::default();
        assert_eq!(reducer.name(), "ExactMatch");
    }

    #[test]
    fn skips_dot_dot_relative_specifier() {
        // ExactMatch only handles root-relative ./path specifiers, not ../path
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("src/foo.ts".to_string());

        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
            &mut cache,
        );

        let reducer = ExactMatchReducer::default();
        let result = reducer.resolve_specifier("../src/foo.ts", Path::new("lib/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }
}
