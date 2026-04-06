//! Tests for FileRelativeReducer.

mod file_relative {
    use std::path::Path;

    use filescope_core::workspace::WorkspaceTopology;
    use filescope_core::{DiagnosticBag, Interner, MemoryFs};
    use filescope_facts::types::FactsMap;
    use filescope_graph::reducer::builtins::file_relative::FileRelativeReducer;
    use filescope_graph::reducer::traits::SpecifierReducer;
    use filescope_graph::reducer::types::{ReducerContext, SpecifierResolution};
    use filescope_graph::types::ImportGraph;
    use rustc_hash::FxHashSet;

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
    fn resolves_sibling_import() {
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

        let reducer = FileRelativeReducer;
        // from src/bar.ts, import ./foo.ts => src/foo.ts
        let result = reducer.resolve_specifier("./foo.ts", Path::new("src/bar.ts"), &mut ctx);
        assert!(
            matches!(result, SpecifierResolution::Resolved { .. }),
            "should resolve sibling import, got: {:?}",
            result
        );
    }

    #[test]
    fn resolves_parent_import() {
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

        let reducer = FileRelativeReducer;
        // from src/deep/bar.ts, import ../foo.ts => src/foo.ts
        let result = reducer.resolve_specifier("../foo.ts", Path::new("src/deep/bar.ts"), &mut ctx);
        assert!(
            matches!(result, SpecifierResolution::Resolved { .. }),
            "should resolve parent import, got: {:?}",
            result
        );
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
        file_set.insert("src/other.ts".to_string());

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

        let reducer = FileRelativeReducer;
        let result = reducer.resolve_specifier("./foo.ts", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_bare_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let file_set = FxHashSet::default();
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

        let reducer = FileRelativeReducer;
        let result = reducer.resolve_specifier("react", Path::new("src/app.ts"), &mut ctx);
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

        let reducer = FileRelativeReducer;
        let result = reducer.resolve_specifier("./foo.ts", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn name_returns_file_relative() {
        let reducer = FileRelativeReducer;
        assert_eq!(reducer.name(), "FileRelative");
    }

    #[test]
    fn no_extension_probing() {
        // FileRelativeReducer only does exact match after path resolution — no extension probing.
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let fs = MemoryFs::new();
        let root = Path::new("/project");
        let mut diags = DiagnosticBag::new();
        let topology = WorkspaceTopology::new(root.to_path_buf(), vec![]);

        let mut file_set = FxHashSet::default();
        // Only "src/foo.ts" is in the set, NOT "src/foo"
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

        let reducer = FileRelativeReducer;
        // Extensionless specifier should NOT resolve — that's ExtensionProbeReducer's job
        let result = reducer.resolve_specifier("./foo", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "FileRelativeReducer should not probe extensions"
        );
    }

    #[test]
    fn context_fingerprint_some_with_file_set() {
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

        let reducer = FileRelativeReducer;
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

        let reducer = FileRelativeReducer;
        assert!(reducer.context_fingerprint(&ctx).is_none());
    }
}
