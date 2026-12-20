use std::path::{Path, PathBuf};

use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::{DiagnosticBag, Interner, MemoryFs};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::package_manager::PackageManagerReducer;
use soll_graph::reducer::builtins::workspace::WorkspaceReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::ImportGraph;

const ROOT: &str = "/project";
const SCRIPT_IMPORTER: &str = "/project/src/app.ts";
const OTHER_IMPORTER: &str = "/project/src/page.vue";

const LOCKFILE: &str = "lockfileVersion: '9.0'\n\npackages:\n\n  lodash@4.17.21:\n    resolution: {integrity: sha512-lodash==}\n\nsnapshots:\n\n  lodash@4.17.21: {}\n";

fn fs() -> MemoryFs {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/project/packages/kit/package.json",
        r#"{"name":"@acme/kit","main":"./src/index.ts"}"#,
    );
    fs.add_file(
        "/project/packages/kit/src/index.ts",
        "export const kit = 1;",
    );
    fs.add_file("/project/pnpm-lock.yaml", LOCKFILE);
    fs
}

fn topology() -> WorkspaceTopology {
    WorkspaceTopology::new(
        PathBuf::from(ROOT),
        vec![WorkspacePackage {
            name: "@acme/kit".to_string(),
            path: PathBuf::from("/project/packages/kit"),
            main_entry: Some("./src/index.ts".to_string()),
            source_entry: None,
        }],
    )
}

fn resolve(
    reducer: &dyn SpecifierReducer,
    specifier: &str,
    from_file: &str,
) -> SpecifierResolution {
    let mut graph = ImportGraph::new();
    let facts = FactsMap::default();
    let mut interner = Interner::new();
    let fs = fs();
    let mut diagnostics = DiagnosticBag::new();
    let topology = topology();
    let mut reducer_cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new(ROOT),
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut reducer_cache,
    };
    reducer.resolve_specifier(specifier, Path::new(from_file), &mut ctx)
}

#[test]
fn workspace_reducer_resolves_a_workspace_package_for_a_file_that_is_not_a_script() {
    let result = resolve(&WorkspaceReducer::new(), "@acme/kit", OTHER_IMPORTER);

    assert!(
        matches!(result, SpecifierResolution::Resolved { .. }),
        "{result:?}"
    );
}

#[test]
fn workspace_reducer_skips_every_import_of_a_script_file() {
    for importer in [
        "/project/src/app.ts",
        "/project/src/app.tsx",
        "/project/src/app.mts",
        "/project/src/app.cts",
        "/project/src/app.js",
        "/project/src/app.jsx",
        "/project/src/app.mjs",
        "/project/src/app.cjs",
    ] {
        let result = resolve(&WorkspaceReducer::new(), "@acme/kit", importer);

        assert_eq!(result, SpecifierResolution::Skip, "{importer}");
    }
}

#[test]
fn package_manager_reducer_classifies_a_locked_package_for_a_file_that_is_not_a_script() {
    let result = resolve(&PackageManagerReducer::new(), "lodash", OTHER_IMPORTER);

    assert_eq!(
        result,
        SpecifierResolution::External {
            package_name: "lodash".to_string()
        }
    );
}

#[test]
fn package_manager_reducer_skips_every_import_of_a_script_file() {
    let result = resolve(&PackageManagerReducer::new(), "lodash", SCRIPT_IMPORTER);

    assert_eq!(result, SpecifierResolution::Skip);
}
