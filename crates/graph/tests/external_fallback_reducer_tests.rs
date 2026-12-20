//! Tests for ExternalFallbackReducer — the tail reducer that classifies any
//! remaining bare specifier as external.

mod external_fallback_reducer {
    use std::path::Path;

    use rustc_hash::FxHashSet;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner, MemoryFs};
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::builtins::external_fallback::ExternalFallbackReducer;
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

    fn run(specifier: &str) -> SpecifierResolution {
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
        ExternalFallbackReducer::new().resolve_specifier(
            specifier,
            Path::new("/project/src/app.ts"),
            &mut ctx,
        )
    }

    /// Pinned by the bug fix: the tail reducer must classify bare specifiers as
    /// External so genuine third-party imports are still reported as such even
    /// after WorkspaceReducer was switched to Skip-on-miss.
    #[test]
    fn external_fallback_reducer_marks_unknown_bare_specifier_external() {
        match run("react") {
            SpecifierResolution::External { package_name } => assert_eq!(package_name, "react"),
            other => panic!("expected External {{ \"react\" }}, got {other:?}"),
        }
    }

    /// Subpath imports use only the package root for the external node name —
    /// `lodash/fp` becomes `lodash`, matching the package-name extraction the
    /// WorkspaceReducer used before the split.
    #[test]
    fn external_fallback_reducer_strips_subpath() {
        match run("lodash/fp") {
            SpecifierResolution::External { package_name } => assert_eq!(package_name, "lodash"),
            other => panic!("expected External {{ \"lodash\" }}, got {other:?}"),
        }
    }

    /// Scoped packages keep their scope: `@scope/pkg/sub` ⇒ `@scope/pkg`.
    #[test]
    fn external_fallback_reducer_preserves_scope() {
        match run("@scope/pkg/sub/path") {
            SpecifierResolution::External { package_name } => {
                assert_eq!(package_name, "@scope/pkg");
            }
            other => panic!("expected External {{ \"@scope/pkg\" }}, got {other:?}"),
        }
    }

    /// Relative specifiers must Skip so the pipeline still emits an Unresolved
    /// placeholder edge (and the relative-without-file-relative diagnostic) for
    /// `./missing` and friends. Marking them External would silently swallow
    /// genuine resolution failures.
    #[test]
    fn external_fallback_reducer_skips_relative_specifier() {
        for spec in ["./foo", "../bar", ".", ".."] {
            assert_eq!(run(spec), SpecifierResolution::Skip, "spec {spec:?}");
        }
    }
}
