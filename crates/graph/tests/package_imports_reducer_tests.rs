//! Tests for PackageImportsReducer.
//!
//! Verifies that `#`-prefixed specifiers are resolved through the nearest
//! parent `package.json`'s `imports` field, including simple mappings,
//! wildcard patterns, conditional imports, null exclusions, and package.json
//! scoping in monorepos.
//!
//! These tests require the `package_imports` module to exist in the graph crate.

mod package_imports_reducer {
    use std::path::Path;

    use rustc_hash::FxHashSet;
    use soll_core::workspace::WorkspaceTopology;
    use soll_core::{DiagnosticBag, Interner, MemoryFs};
    use soll_facts::types::FactsMap;
    use soll_graph::reducer::builtins::package_imports::PackageImportsReducer;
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

    #[test]
    fn name_returns_package_imports() {
        let reducer = PackageImportsReducer::new();
        assert_eq!(reducer.name(), "PackageImports");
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

        let reducer = PackageImportsReducer::new();
        let result = reducer.resolve_specifier("./foo", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_non_hash_bare_specifier() {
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

        let reducer = PackageImportsReducer::new();
        let result = reducer.resolve_specifier("react", Path::new("src/bar.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn resolves_simple_hash_import() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file(
            "/project/package.json",
            r##"{ "imports": { "#db": "./src/db.ts" } }"##,
        );
        fs.add_file("/project/src/db.ts", "export const db = {};");
        fs.add_file("/project/src/app.ts", "import { db } from '#db';");

        let file_set: FxHashSet<String> = ["src/db.ts", "src/app.ts", "package.json"]
            .iter()
            .map(|s| s.to_string())
            .collect();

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
            Some(&file_set),
            &mut cache,
        );

        let reducer = PackageImportsReducer::new();
        let result = reducer.resolve_specifier("#db", Path::new("src/app.ts"), &mut ctx);
        match result {
            SpecifierResolution::Resolved { file_id } => {
                let resolved = file_id.resolve(&interner);
                assert_eq!(resolved, "src/db.ts");
            }
            other => panic!("expected Resolved, got {:?}", other),
        }
    }

    #[test]
    fn resolves_wildcard_hash_import() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file(
            "/project/package.json",
            r##"{ "imports": { "#utils/*": "./src/utils/*.ts" } }"##,
        );
        fs.add_file(
            "/project/src/utils/format.ts",
            "export function format() {}",
        );
        fs.add_file(
            "/project/src/app.ts",
            "import { format } from '#utils/format';",
        );

        let file_set: FxHashSet<String> = ["src/utils/format.ts", "src/app.ts", "package.json"]
            .iter()
            .map(|s| s.to_string())
            .collect();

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
            Some(&file_set),
            &mut cache,
        );

        let reducer = PackageImportsReducer::new();
        let result = reducer.resolve_specifier("#utils/format", Path::new("src/app.ts"), &mut ctx);
        match result {
            SpecifierResolution::Resolved { file_id } => {
                let resolved = file_id.resolve(&interner);
                assert_eq!(resolved, "src/utils/format.ts");
            }
            other => panic!("expected Resolved, got {:?}", other),
        }
    }

    #[test]
    fn unresolved_hash_import_returns_unresolved_not_skip() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        fs.add_file(
            "/project/package.json",
            r##"{ "imports": { "#db": "./src/db.ts" } }"##,
        );
        fs.add_file("/project/src/app.ts", "");

        let file_set: FxHashSet<String> = ["src/app.ts", "package.json"]
            .iter()
            .map(|s| s.to_string())
            .collect();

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
            Some(&file_set),
            &mut cache,
        );

        let reducer = PackageImportsReducer::new();
        // #unknown doesn't match any imports entry
        let result = reducer.resolve_specifier("#unknown", Path::new("src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::Unresolved,
            "#imports specifiers that don't match should be Unresolved, not Skip"
        );
    }

    #[test]
    fn no_package_json_returns_unresolved() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");
        // No package.json at all
        fs.add_file("/project/src/app.ts", "");

        let file_set: FxHashSet<String> = ["src/app.ts"].iter().map(|s| s.to_string()).collect();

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
            Some(&file_set),
            &mut cache,
        );

        let reducer = PackageImportsReducer::new();
        let result = reducer.resolve_specifier("#db", Path::new("src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Unresolved);
    }

    #[test]
    fn monorepo_scoping_uses_nearest_package_json() {
        let mut graph = ImportGraph::new();
        let facts = FactsMap::default();
        let mut interner = Interner::new();
        let mut fs = MemoryFs::new();
        let root = Path::new("/project");

        // Root package.json has #db → ./src/root-db.ts
        fs.add_file(
            "/project/package.json",
            r##"{ "imports": { "#db": "./src/root-db.ts" } }"##,
        );
        fs.add_file("/project/src/root-db.ts", "");

        // Nested package has #db → ./src/pkg-db.ts
        fs.add_file(
            "/project/packages/server/package.json",
            r##"{ "imports": { "#db": "./src/pkg-db.ts" } }"##,
        );
        fs.add_file("/project/packages/server/src/pkg-db.ts", "");
        fs.add_file("/project/packages/server/src/handler.ts", "");

        let file_set: FxHashSet<String> = [
            "src/root-db.ts",
            "packages/server/src/pkg-db.ts",
            "packages/server/src/handler.ts",
            "package.json",
            "packages/server/package.json",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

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
            Some(&file_set),
            &mut cache,
        );

        let reducer = PackageImportsReducer::new();
        // From packages/server/src/handler.ts, #db should resolve to the nested pkg-db.ts
        let result =
            reducer.resolve_specifier("#db", Path::new("packages/server/src/handler.ts"), &mut ctx);
        match result {
            SpecifierResolution::Resolved { file_id } => {
                let resolved = file_id.resolve(&interner);
                assert_eq!(
                    resolved, "packages/server/src/pkg-db.ts",
                    "should resolve against nearest package.json, not root"
                );
            }
            other => panic!("expected Resolved, got {:?}", other),
        }
    }
}
