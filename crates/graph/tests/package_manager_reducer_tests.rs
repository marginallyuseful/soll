//! Tests for the PackageManagerReducer specifier reducer.

use std::path::Path;

use rustc_hash::FxHashSet;

use filescope_core::config::FilescopeConfig;
use filescope_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use filescope_facts::types::FactsMap;

use filescope_graph::reducer::builtins::package_manager::PackageManagerReducer;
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
    }
}

/// Creates a MemoryFs with a pnpm lockfile containing lodash, react, @scope/pkg.
fn vfs_with_lockfile() -> MemoryFs {
    let mut vfs = MemoryFs::new();
    vfs.add_file("/project/pnpm-lock.yaml", PNPM_LOCKFILE);
    vfs
}

mod package_manager_reducer {
    use super::*;

    #[test]
    fn name_returns_package_manager() {
        let reducer = PackageManagerReducer::new();
        assert_eq!(reducer.name(), "PackageManager");
    }

    #[test]
    fn skips_relative_specifiers() {
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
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
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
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
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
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
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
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
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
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
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
        );

        // Unknown package should Skip (let downstream reducers try)
        let result =
            reducer.resolve_specifier("unknown-pkg", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn skips_node_builtin_specifiers() {
        let reducer = PackageManagerReducer::new();
        let vfs = vfs_with_lockfile();

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
        );

        // "node:fs" should skip — not a lockfile concern
        let result =
            reducer.resolve_specifier("node:fs", Path::new("/project/src/app.ts"), &mut ctx);
        assert_eq!(result, SpecifierResolution::Skip);
    }

    #[test]
    fn context_fingerprint_changes_with_lockfile_content() {
        let reducer = PackageManagerReducer::new();

        // First VFS: pnpm lockfile with lodash
        let mut vfs1 = MemoryFs::new();
        vfs1.add_file(
            "/project/pnpm-lock.yaml",
            "lockfileVersion: '9.0'\npackages:\n  lodash@4.17.21:\n    resolution: {integrity: sha512-a==}\nsnapshots:\n  lodash@4.17.21: {}\n",
        );

        // Second VFS: pnpm lockfile with react
        let mut vfs2 = MemoryFs::new();
        vfs2.add_file(
            "/project/pnpm-lock.yaml",
            "lockfileVersion: '9.0'\npackages:\n  react@18.3.0:\n    resolution: {integrity: sha512-b==}\nsnapshots:\n  react@18.3.0: {}\n",
        );

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();

        let ctx1 = make_ctx(
            &mut graph,
            &mut interner,
            &vfs1,
            &mut diag,
            &topology,
            &facts,
            None,
        );
        let fp1 = reducer.context_fingerprint(&ctx1);

        let mut graph2 = ImportGraph::new();
        let mut interner2 = Interner::new();
        let mut diag2 = DiagnosticBag::new();

        let ctx2 = make_ctx(
            &mut graph2,
            &mut interner2,
            &vfs2,
            &mut diag2,
            &topology,
            &facts,
            None,
        );
        let fp2 = reducer.context_fingerprint(&ctx2);

        assert!(fp1.is_some());
        assert!(fp2.is_some());
        assert_ne!(
            fp1, fp2,
            "different lockfile contents should produce different fingerprints"
        );
    }

    #[test]
    fn no_lockfile_skips_everything() {
        let reducer = PackageManagerReducer::new();
        let vfs = MemoryFs::new(); // No lockfile

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let mut ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
        );

        assert_eq!(
            reducer.resolve_specifier("lodash", Path::new("/project/src/app.ts"), &mut ctx),
            SpecifierResolution::Skip
        );
    }

    #[test]
    fn no_lockfile_fingerprint_returns_none() {
        let reducer = PackageManagerReducer::new();
        let vfs = MemoryFs::new(); // No lockfile

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let mut diag = DiagnosticBag::new();
        let topology = WorkspaceTopology::empty();
        let facts = FactsMap::default();
        let ctx = make_ctx(
            &mut graph,
            &mut interner,
            &vfs,
            &mut diag,
            &topology,
            &facts,
            None,
        );

        assert_eq!(
            reducer.context_fingerprint(&ctx),
            None,
            "no lockfile means no fingerprint"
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
        let pipeline = compose_pipeline(&config);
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
        let pipeline = compose_pipeline(&config);
        let names: Vec<_> = pipeline.specifier_reducer_names().collect();
        assert!(
            !names.contains(&"PackageManager"),
            "pipeline should NOT contain PackageManager reducer, got: {:?}",
            names
        );
    }
}
