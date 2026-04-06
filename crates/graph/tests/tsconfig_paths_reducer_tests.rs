//! Tests for TsconfigPathsReducer.

mod tsconfig_paths_reducer {
    use std::path::Path;

    use filescope_core::workspace::WorkspaceTopology;
    use filescope_core::{DiagnosticBag, Interner, MemoryFs};
    use filescope_facts::types::FactsMap;
    use filescope_graph::reducer::builtins::tsconfig_paths::TsconfigPathsReducer;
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
    fn name_returns_tsconfig_paths() {
        let reducer = TsconfigPathsReducer::new();
        assert_eq!(reducer.name(), "TsconfigPaths");
    }

    #[test]
    fn skips_relative_specifier() {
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

        let reducer = TsconfigPathsReducer::new();
        let result = reducer.resolve_specifier("./foo", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "relative specifiers should be skipped"
        );
    }

    #[test]
    fn skips_when_no_tsconfig() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file("/project/src/bar.ts", "");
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

        let reducer = TsconfigPathsReducer::new();
        let result = reducer.resolve_specifier("@app/utils", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "should skip when no tsconfig.json found"
        );
    }

    #[test]
    fn resolves_path_alias() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");

        // Set up tsconfig.json with path alias
        fs.add_file(
            "/project/tsconfig.json",
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@app/*": ["./src/*"] } } }"#,
        );
        // The target file must exist
        fs.add_file("/project/src/utils.ts", "export function helper() {}");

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

        let reducer = TsconfigPathsReducer::new();
        // @app/utils should resolve to src/utils.ts via the paths alias
        let result =
            reducer.resolve_specifier("@app/utils", Path::new("/project/src/bar.ts"), &mut ctx);
        assert!(
            matches!(result, SpecifierResolution::Resolved { .. }),
            "should resolve path alias @app/utils, got: {:?}",
            result
        );
    }

    #[test]
    fn skips_unmatched_bare_specifier() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");

        fs.add_file(
            "/project/tsconfig.json",
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@app/*": ["./src/*"] } } }"#,
        );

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

        let reducer = TsconfigPathsReducer::new();
        // "react" doesn't match any paths pattern
        let result = reducer.resolve_specifier("react", Path::new("/project/src/bar.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Skip,
            "should skip unmatched bare specifier"
        );
    }

    #[test]
    fn context_fingerprint_is_none() {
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

        let reducer = TsconfigPathsReducer::new();
        // TsconfigPaths depends on tsconfig.json content, not the file_set.
        // For now, fingerprint is None (config-level invalidation handles it).
        assert!(reducer.context_fingerprint(&ctx).is_none());
    }
}
