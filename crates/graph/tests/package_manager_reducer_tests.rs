//! Tests for the PackageManagerReducer specifier reducer.

use std::path::Path;

use rustc_hash::FxHashSet;

use filescope_core::config::FilescopeConfig;
use filescope_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use filescope_facts::types::FactsMap;

use filescope_resolver::dependency_index::LockfileDependencyIndex;
use filescope_resolver::lockfile::load_dependency_index;

use filescope_graph::reducer::builtins::package_manager::PackageManagerReducer;
use filescope_graph::reducer::cache::ReducerCache;
use filescope_graph::reducer::traits::SpecifierReducer;
use filescope_graph::reducer::types::{ReducerContext, SpecifierResolution};
use filescope_graph::types::ImportGraph;

/// Minimal pnpm v9 lockfile fixture with lodash, react, and @scope/pkg.
const PNPM_LOCKFILE: &str = r#"lockfileVersion: '9.0'

settings:
  autoInstallPeers: true
  excludeLinksFromLockfile: false

importers:

  .:
    dependencies:
      lodash:
        specifier: ^4.17.21
        version: 4.17.21
      react:
        specifier: ^18.3.0
        version: 18.3.0
      '@scope/pkg':
        specifier: ^1.0.0
        version: 1.0.0

packages:

  lodash@4.17.21:
    resolution: {integrity: sha512-lodash==}

  react@18.3.0:
    resolution: {integrity: sha512-react==}

  '@scope/pkg@1.0.0':
    resolution: {integrity: sha512-scope==}

snapshots:

  lodash@4.17.21: {}
  react@18.3.0: {}
  '@scope/pkg@1.0.0': {}
"#;

/// Helper to create a ReducerContext for testing with a pnpm lockfile.
fn make_ctx<'a>(
    graph: &'a mut ImportGraph,
    interner: &'a mut Interner,
    vfs: &'a dyn filescope_core::Vfs,
    diagnostics: &'a mut DiagnosticBag,
    topology: &'a WorkspaceTopology,
    facts: &'a FactsMap,
    config: Option<&'a FilescopeConfig>,
    reducer_cache: &'a mut ReducerCache,
) -> ReducerContext<'a> {
    ReducerContext {
        graph,
        facts,
        interner,
        vfs,
        root: Path::new("/project"),
        diagnostics,
        topology,
        file_set: None,
        extension_index: None,
        config,
        reducer_cache,
    }
}

/// Creates a MemoryFs with a pnpm lockfile containing lodash, react, @scope/pkg.
fn vfs_with_lockfile() -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file("/project/pnpm-lock.yaml", PNPM_LOCKFILE);
    vfs
}

/// Creates a PackageManagerReducer with the index loaded from the given VFS.
fn reducer_from_vfs(vfs: &MemoryFs) -> PackageManagerReducer {
    let index = load_dependency_index(Path::new("/project"), vfs)
        .ok()
        .flatten()
        .unwrap_or_default();
    PackageManagerReducer::new(index)
}

mod package_manager_reducer {
    use super::*;

    #[test]
    fn name_returns_package_manager() {
        let reducer = PackageManagerReducer::new(LockfileDependencyIndex::new());
        assert_eq!(reducer.name(), "PackageManager");
    }

    #[test]
    fn skips_relative_specifiers() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        assert_eq!(
            reducer.resolve_specifier("./foo", Path::new("/project/src/bar.ts"), &mut ctx),
            SpecifierResolution::Skip
        );
        assert_eq!(
            reducer.resolve_specifier("../foo", Path::new("/project/src/bar.ts"), &mut ctx),
            SpecifierResolution::Skip
        );
        assert_eq!(
            reducer.resolve_specifier(".", Path::new("/project/src/bar.ts"), &mut ctx),
            SpecifierResolution::Skip
        );
    }

    #[test]
    fn resolves_known_package_as_external() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("lodash", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "lodash".to_string()
            }
        );
    }

    #[test]
    fn resolves_scoped_package_as_external() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        let result =
            reducer.resolve_specifier("@scope/pkg", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "@scope/pkg".to_string()
            }
        );
    }

    #[test]
    fn resolves_deep_import_of_known_package() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        // Deep imports like "lodash/merge" should resolve to "lodash"
        let result =
            reducer.resolve_specifier("lodash/merge", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "lodash".to_string()
            }
        );
    }

    #[test]
    fn resolves_deep_import_of_scoped_package() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        // "@scope/pkg/utils" should resolve to "@scope/pkg"
        let result = reducer.resolve_specifier(
            "@scope/pkg/utils",
            Path::new("/project/src/app.ts"),
            &mut ctx,
        );
        assert_eq!(
            result,
            SpecifierResolution::External {
                package_name: "@scope/pkg".to_string()
            }
        );
    }

    #[test]
    fn skips_unknown_packages() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        // Unknown package should Skip (let downstream reducers try)
        let result =
            reducer.resolve_specifier("unknown-pkg", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_node_builtin_specifiers() {
        let vfs = vfs_with_lockfile();
        let reducer = reducer_from_vfs(&vfs);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        // "node:fs" should skip — not a lockfile concern
        let result =
            reducer.resolve_specifier("node:fs", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn empty_index_skips_everything() {
        let index = LockfileDependencyIndex::new();
        let reducer = PackageManagerReducer::new(index);
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut cache = ReducerCache::new();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
            &mut cache,
        );

        assert_eq!(
            reducer.resolve_specifier("lodash", Path::new("/project/src/app.ts"), &mut ctx),
            SpecifierResolution::Skip
        );
    }
}

mod compose_pipeline_package_manager {
    use filescope_core::config::{FilescopeConfig, ResolveConfig};
    use filescope_graph::compose::compose_pipeline;

    #[test]
    fn includes_package_manager_reducer_when_enabled() {
        let config = FilescopeConfig {
            resolve: ResolveConfig {
                file_relative: false,
                tsconfig_paths: false,
                workspaces: false,
                package_manager: true,
            },
            ..Default::default()
        };
        let pipeline = compose_pipeline(&config, None);
        let names: Vec<_> = pipeline.specifier_reducer_names().collect();
        assert!(
            names.contains(&"PackageManager"),
            "pipeline should contain PackageManager reducer, got: {:?}",
            names
        );
    }

    #[test]
    fn excludes_package_manager_reducer_when_disabled() {
        let config = FilescopeConfig {
            resolve: ResolveConfig {
                file_relative: false,
                tsconfig_paths: false,
                workspaces: false,
                package_manager: false,
            },
            ..Default::default()
        };
        let pipeline = compose_pipeline(&config, None);
        let names: Vec<_> = pipeline.specifier_reducer_names().collect();
        assert!(
            !names.contains(&"PackageManager"),
            "pipeline should NOT contain PackageManager reducer, got: {:?}",
            names
        );
    }
}
