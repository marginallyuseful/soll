//! Tests for the PackageManagerReducer specifier reducer.

use std::path::Path;

use rustc_hash::FxHashSet;

use filescope_core::config::FilescopeConfig;
use filescope_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use filescope_facts::types::FactsMap;
use filescope_resolver::dependency_index::{ExternalDependency, LockfileDependencyIndex};

use filescope_graph::reducer::builtins::package_manager::PackageManagerReducer;
use filescope_graph::reducer::traits::SpecifierReducer;
use filescope_graph::reducer::types::{ReducerContext, SpecifierResolution};
use filescope_graph::types::ImportGraph;

/// Helper to create a ReducerContext for testing.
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

mod package_manager_reducer {
    use super::*;

    fn make_index_with_lodash() -> LockfileDependencyIndex {
        let mut index = LockfileDependencyIndex::new();
        index.insert(ExternalDependency {
            package_name: "lodash".to_string(),
            version: "4.17.21".to_string(),
        });
        index.insert(ExternalDependency {
            package_name: "react".to_string(),
            version: "18.3.0".to_string(),
        });
        index.insert(ExternalDependency {
            package_name: "@scope/pkg".to_string(),
            version: "1.0.0".to_string(),
        });
        index
    }

    #[test]
    fn name_returns_package_manager() {
        let index = LockfileDependencyIndex::new();
        let reducer = PackageManagerReducer::new(index);
        assert_eq!(reducer.name(), "PackageManager");
    }

    #[test]
    fn skips_relative_specifiers() {
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
        let index = make_index_with_lodash();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
    fn context_fingerprint_changes_with_index() {
        let mut index1 = LockfileDependencyIndex::new();
        index1.insert(ExternalDependency {
            package_name: "lodash".to_string(),
            version: "4.17.21".to_string(),
        });
        let reducer1 = PackageManagerReducer::new(index1);

        let mut index2 = LockfileDependencyIndex::new();
        index2.insert(ExternalDependency {
            package_name: "react".to_string(),
            version: "18.3.0".to_string(),
        });
        let reducer2 = PackageManagerReducer::new(index2);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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

        let fp1 = reducer1.context_fingerprint(&ctx);
        let fp2 = reducer2.context_fingerprint(&ctx);
        assert!(fp1.is_some());
        assert!(fp2.is_some());
        assert_ne!(
            fp1, fp2,
            "different index contents should produce different fingerprints"
        );
    }

    #[test]
    fn empty_index_skips_everything() {
        let index = LockfileDependencyIndex::new();
        let reducer = PackageManagerReducer::new(index);

        let mut graph = ImportGraph::new();
        let mut interner = Interner::new();
        let vfs = MemoryFs::new();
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
}

mod compose_pipeline_package_manager {
    use filescope_core::config::{FilescopeConfig, ResolveConfig};
    use filescope_graph::compose::compose_pipeline;
    use filescope_resolver::dependency_index::LockfileDependencyIndex;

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
        let index = LockfileDependencyIndex::new();
        let pipeline = compose_pipeline(&config, Some(index));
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
