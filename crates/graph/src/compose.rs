//! Config-driven pipeline composition.
//!
//! [`compose_pipeline`] builds a [`Pipeline`] from a [`SollConfig`] and
//! [`PluginReducers`], conditionally including core reducers based on config
//! flags and appending plugin-contributed reducers from the plugin collection.

use std::sync::Arc;

use soll_core::config::SollConfig;

use crate::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use crate::reducer::builtins::browser_test::BrowserTestReducer;
use crate::reducer::builtins::build_output::BuildOutputReducer;
use crate::reducer::builtins::bundler::BundlerReducer;
use crate::reducer::builtins::compiled_output::CompiledOutputReducer;
use crate::reducer::builtins::css_pipeline::CssPipelineReducer;
use crate::reducer::builtins::exact_match::ExactMatchReducer;
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::external_fallback::ExternalFallbackReducer;
use crate::reducer::builtins::file_relative::FileRelativeReducer;
use crate::reducer::builtins::importer_split::ForImporters;
use crate::reducer::builtins::package_imports::PackageImportsReducer;
use crate::reducer::builtins::package_manager::PackageManagerReducer;
use crate::reducer::builtins::package_node::PackageNodeReducer;
use crate::reducer::builtins::playwright_config::PlaywrightConfigReducer;
use crate::reducer::builtins::root_dirs::RootDirsReducer;
use crate::reducer::builtins::stylesheet_loads::StylesheetLoadEdgeReducer;
use crate::reducer::builtins::symlink_folders::SymlinkFolderEdgeReducer;
use crate::reducer::builtins::symlink_targets::SymlinkTargetEdgeReducer;
use crate::reducer::builtins::ts_replay::{SharedReplay, TsReplayReducer};
use crate::reducer::builtins::tsconfig_dep::TsconfigDepReducer;
use crate::reducer::builtins::vite_config::ViteConfigReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::Pipeline;
use crate::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

/// Pre-extracted reducer collections from a plugin registry.
///
/// This struct decouples [`compose_pipeline`] from the `PluginRegistry` type,
/// avoiding a circular dependency between `soll-graph` and `soll-plugin`.
/// The plugin crate constructs a `PluginReducers` via
/// `PluginRegistry::build_reducers()` and passes it to `compose_pipeline`.
///
/// Each field contains boxed trait objects in the order they should be added
/// to the pipeline. The pipeline ordering is:
/// 1. Early specifier reducers (language-specific: Kotlin, PHP, Rust, GHA)
/// 2. Core: ExactMatchReducer
/// 3. Late specifier reducers for script files (framework aliases:
///    VitestAlias), then TsReplayReducer (always)
/// 4. Core: FileRelativeReducer (if file_relative), CompiledOutputReducer
///    (always): a relative `.js` path without a file resolves to its
///    TypeScript source, then ExtensionProbeReducer (if file_relative)
/// 5. Core: PackageManagerReducer (if package_manager), then the late
///    specifier reducers for other files
/// 6. Core: PackageImportsReducer (if package_imports)
/// 7. Core: WorkspaceReducer (if workspaces) — Skip-on-miss
/// 8. Core: TsconfigDepReducer and PackageNodeReducer (always)
/// 9. Core: ExternalFallbackReducer (always) — tail; classifies any remaining
///    bare specifier as an unresolved workspace import or as external
///     9b. Core: SymlinkFolderEdgeReducer (always), before the graph reducers
/// 10. Graph reducers (Jest/Vitest/Bun config wiring)
///     10b. Core: BundlerReducer (if bundler), BrowserTestReducer (if browser-test)
///     10c. Core: SymlinkTargetEdgeReducer (always)
/// 11. Core: BarrelClassifierReducer (if barrels)
/// 12. Enrichment reducers (RustTestFilter)
pub struct PluginReducers {
    /// Specifier reducers that run before core reducers (language-specific).
    pub early_specifier_reducers: Vec<Box<dyn SpecifierReducer>>,
    /// Specifier reducers that run after ExactMatch and before the TypeScript replay
    /// for script files, and after the package manager reducer for other files.
    pub late_specifier_reducers: Vec<Box<dyn SpecifierReducer>>,
    /// Graph reducers from plugins (e.g. Jest/Vitest/Bun config wiring).
    pub graph_reducers: Vec<Box<dyn GraphReducer>>,
    /// Enrichment reducers from plugins (e.g. RustTestFilter).
    pub enrichment_reducers: Vec<Box<dyn EnrichmentReducer>>,
}

impl PluginReducers {
    /// Creates an empty `PluginReducers` with no reducers.
    ///
    /// Useful for tests or scenarios where no plugins are active.
    pub fn empty() -> Self {
        Self {
            early_specifier_reducers: Vec::new(),
            late_specifier_reducers: Vec::new(),
            graph_reducers: Vec::new(),
            enrichment_reducers: Vec::new(),
        }
    }
}

/// Builds a reducer [`Pipeline`] from a [`SollConfig`] and [`PluginReducers`].
///
/// Pipeline ordering:
/// 1. Plugin early specifier reducers (language-specific: Kotlin, PHP, Rust, GHA)
/// 2. Core: ExactMatchReducer (always)
/// 3. Plugin late specifier reducers for script files (framework aliases:
///    VitestAlias), then Core: TsReplayReducer (always). An alias of the test
///    runner wins over the TypeScript resolution, as it does at run time.
///    TsReplayReducer is the only other resolver for bare and relative
///    specifiers of script files in every configuration. Later reducers see
///    only the specifiers of other files.
/// 4. Core: FileRelativeReducer (if file_relative), CompiledOutputReducer
///    (always): a relative `.js` path without a file resolves to its
///    TypeScript source, then ExtensionProbeReducer (if file_relative)
/// 5. Core: PackageManagerReducer (if package_manager), then the plugin late
///    specifier reducers for other files. The order for other files is the
///    order that applied before the TypeScript replay became always on.
/// 6. Core: PackageImportsReducer (if package_imports)
/// 7. Core: WorkspaceReducer (if workspaces) — Skip-on-miss; defers external
///    classification to the tail [`ExternalFallbackReducer`]
/// 8. Core: TsconfigDepReducer and PackageNodeReducer (always)
/// 9. Core: ExternalFallbackReducer (always) — tail; any bare specifier still
///    unresolved at this point stays unresolved if it names a workspace
///    package, and is classified as external otherwise
///     9b. Core: SymlinkFolderEdgeReducer (always), before the plugin graph reducers
/// 10. Plugin graph reducers (Jest/Vitest/Bun config wiring)
///     10b. Core: BundlerReducer (if bundler), BrowserTestReducer (if browser-test)
///     10c. Core: SymlinkTargetEdgeReducer (always)
/// 11. Core: BarrelClassifierReducer (if barrels)
/// 12. Plugin enrichment reducers (RustTestFilter)
pub fn compose_pipeline(config: &SollConfig, reducers: PluginReducers) -> Pipeline {
    let mut p = Pipeline::new();

    // 1. Plugin early specifier reducers (language-specific).
    for reducer in reducers.early_specifier_reducers {
        p = p.add_specifier_reducer_boxed(reducer);
    }

    // 2. Core: ExactMatchReducer (always present).
    let replay = Arc::new(SharedReplay::default());
    p = p.add_specifier_reducer(ExactMatchReducer);

    let (late_for_scripts, late_for_others): (Vec<_>, Vec<_>) = reducers
        .late_specifier_reducers
        .into_iter()
        .map(ForImporters::split)
        .unzip();
    for reducer in late_for_scripts {
        p = p.add_specifier_reducer(reducer);
    }
    p = p.add_specifier_reducer(TsReplayReducer::sharing(Arc::clone(&replay)));

    // 4-5. Core: file-relative and package-manager reducers.
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(FileRelativeReducer);
    }
    p = p.add_specifier_reducer(CompiledOutputReducer::new());
    p = p.add_specifier_reducer(BuildOutputReducer::new());
    p = p.add_specifier_reducer(RootDirsReducer::sharing(Arc::clone(&replay)));
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(ExtensionProbeReducer::new());
    }
    if config.resolve.package_manager {
        p = p.add_specifier_reducer(PackageManagerReducer::new());
    }
    for reducer in late_for_others {
        p = p.add_specifier_reducer(reducer);
    }

    // 6. Core: PackageImportsReducer (if package_imports).
    if config.resolve.package_imports {
        p = p.add_specifier_reducer(PackageImportsReducer::new());
    }

    // 7-8. Core: workspace and tsconfig reducers.
    if config.resolve.workspaces {
        p = p.add_specifier_reducer(WorkspaceReducer::new());
    }
    // 8b. Wire source→tsconfig and tsconfig→extends edges so tsconfig
    // changes propagate through the affected-set BFS.
    p = p.add_graph_reducer(TsconfigDepReducer::new());
    p = p.add_graph_reducer(PackageNodeReducer::new());
    p = p.add_graph_reducer(StylesheetLoadEdgeReducer::new());

    // 9. Tail reducer that classifies any remaining bare specifier.
    // Always present so genuine third-party imports are still reported as
    // External even when WorkspaceReducer / PackageManagerReducer are off
    // (or skipped a particular specifier).
    p = p.add_specifier_reducer(ExternalFallbackReducer::new());

    p = p.add_graph_reducer(SymlinkFolderEdgeReducer::sharing(Arc::clone(&replay)));

    // 10. Plugin graph reducers.
    for reducer in reducers.graph_reducers {
        p = p.add_graph_reducer_boxed(reducer);
    }

    // 10b. Plugin-scoped graph reducers (provision-gated).
    // BundlerReducer must run before ViteConfigReducer (chunk nodes must exist
    // before vite.config edges are wired) and before BrowserTestReducer (chunk
    // nodes must exist when browser-test validates edges).
    if config.analysis.bundler {
        p = p.add_graph_reducer(BundlerReducer::new());
        p = p.add_graph_reducer(ViteConfigReducer::new());
        p = p.add_graph_reducer(CssPipelineReducer::new());
    }
    if config.analysis.browser_test {
        p = p.add_graph_reducer(BrowserTestReducer::new());
    }
    p = p.add_graph_reducer(PlaywrightConfigReducer::new());
    p = p.add_graph_reducer(SymlinkTargetEdgeReducer::new());

    // 11. Core: BarrelClassifierReducer (conditional).
    if config.analysis.barrels {
        p = p.add_enrichment_reducer(BarrelClassifierReducer::new());
    }

    // 12. Plugin enrichment reducers.
    for reducer in reducers.enrichment_reducers {
        p = p.add_enrichment_reducer_boxed(reducer);
    }

    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::config::SollConfig;

    #[test]
    fn compose_pipeline_with_empty_reducers_includes_core() {
        let config = SollConfig::default();
        let reducers = PluginReducers::empty();
        let pipeline = compose_pipeline(&config, reducers);
        let names: Vec<&str> = pipeline.specifier_reducer_names().collect();
        assert!(names.contains(&"ExactMatch"));
    }

    #[test]
    fn compose_pipeline_with_plugin_reducers_includes_core_and_plugin() {
        let config = SollConfig::default();
        let reducers = PluginReducers {
            early_specifier_reducers: vec![
                Box::new(crate::reducer::builtins::kotlin::KotlinReducer::new()),
                Box::new(crate::reducer::builtins::php::PhpReducer::new()),
                Box::new(crate::reducer::builtins::rust::RustReducer::new()),
                Box::new(crate::reducer::builtins::gha::GhaReducer),
            ],
            late_specifier_reducers: vec![],
            graph_reducers: vec![],
            enrichment_reducers: vec![],
        };
        let pipeline = compose_pipeline(&config, reducers);
        let names: Vec<&str> = pipeline.specifier_reducer_names().collect();
        // Core reducers present
        assert!(names.contains(&"ExactMatch"));
        // Plugin reducers present
        assert!(names.contains(&"Kotlin"));
        assert!(names.contains(&"Rust"));
        assert!(names.contains(&"Gha"));
        assert!(names.contains(&"Php"));
    }
}
