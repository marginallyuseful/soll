//! Tests for ExactMatchReducer.

mod exact_match {
    use std::path::Path;

    use filescope_core::workspace::WorkspaceTopology;
    use filescope_core::{DiagnosticBag, Interner, MemoryFs};
    use filescope_facts::types::FactsMap;
    use filescope_graph::reducer::builtins::exact_match::ExactMatchReducer;
    use filescope_graph::reducer::traits::SpecifierReducer;
    use filescope_graph::reducer::types::{ReducerContext, SpecifierResolution};
    use filescope_graph::types::ImportGraph;
    use rustc_hash::FxHashSet;

    /// Creates a ReducerContext with a file_set for testing.
    fn make_ctx<'a>(
        graph: &'a mut ImportGraph,
        facts: &'a FactsMap,
        interner: &'a mut Interner,
        vfs: &'a dyn filescope_core::Vfs,
        root: &'a Path,
        diagnostics: &'a mut DiagnosticBag,
        topology: &'a WorkspaceTopology,
        file_set: Option<&'a FxHashSet<String>>,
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
        }
    }

    #[test]
    fn resolves_root_relative_specifier_in_file_set() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("src/foo.ts".to_string());

        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
        );

        let reducer = ExactMatchReducer;
        let result =
            reducer.resolve_specifier("./src/foo.ts", Path::new("irrelevant.ts"), &mut ctx);

        assert!(
            matches!(result, SpecifierResolution::Resolved { .. }),
            "should resolve root-relative specifier found in file_set, got: {:?}",
            result
        );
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

        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
        );

        let reducer = ExactMatchReducer;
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

        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
        );

        let reducer = ExactMatchReducer;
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

        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            None,
        );

        let reducer = ExactMatchReducer;
        let result = reducer.resolve_specifier("./src/foo.ts", Path::new("index.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn name_returns_exact_match() {
        let reducer = ExactMatchReducer;
        assert_eq!(reducer.name(), "ExactMatch");
    }

    #[test]
    fn context_fingerprint_depends_on_file_set() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        file_set.insert("a.ts".to_string());

        let ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
        );

        let reducer = ExactMatchReducer;
        assert!(reducer.context_fingerprint(&ctx).is_some());
    }

    #[test]
    fn context_fingerprint_none_without_file_set() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            None,
        );

        let reducer = ExactMatchReducer;
        assert!(reducer.context_fingerprint(&ctx).is_none());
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

        let mut ctx = make_ctx(
            &mut graph,
            &facts,
            &mut interner,
            &fs,
            root,
            &mut diags,
            &topology,
            Some(&file_set),
        );

        let reducer = ExactMatchReducer;
        let result = reducer.resolve_specifier("../src/foo.ts", Path::new("lib/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }
}
