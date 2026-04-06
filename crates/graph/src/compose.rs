//! Config-driven pipeline composition.
//!
//! [`compose_pipeline`] builds a [`Pipeline`] from a [`FilescopeConfig`],
//! conditionally including reducers based on the config's feature flags.
//! This replaces the hardcoded pipeline construction in `FactsPipelineBuilder::build()`.

use filescope_core::config::FilescopeConfig;
use filescope_resolver::dependency_index::LockfileDependencyIndex;

use crate::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::package_manager::PackageManagerReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::Pipeline;

/// Builds a reducer [`Pipeline`] from a [`FilescopeConfig`].
///
/// Conditionally adds reducers based on the config's feature flags:
/// - `resolve.file_relative` → [`ExtensionProbeReducer`] (specifier)
/// - `resolve.package_manager` → [`PackageManagerReducer`] (specifier, requires `dependency_index`)
/// - `resolve.workspaces` → [`WorkspaceReducer`] (specifier)
/// - `analysis.barrels` → [`BarrelClassifierReducer`] (enrichment)
///
/// The `PackageManagerReducer` is added before `WorkspaceReducer` so that
/// lockfile-known packages are resolved as `External` before the workspace
/// reducer attempts workspace-level resolution.
///
/// When a flag is `false`, the corresponding reducer is omitted entirely,
/// saving both setup and per-specifier dispatch costs.
pub fn compose_pipeline(
    config: &FilescopeConfig,
    dependency_index: Option<LockfileDependencyIndex>,
) -> Pipeline {
    let mut p = Pipeline::new();
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(ExtensionProbeReducer::new());
    }
    if config.resolve.package_manager {
        if let Some(index) = dependency_index {
            p = p.add_specifier_reducer(PackageManagerReducer::new(index));
        }
    }
    if config.resolve.workspaces {
        p = p.add_specifier_reducer(WorkspaceReducer::new());
    }
    if config.analysis.barrels {
        p = p.add_enrichment_reducer(BarrelClassifierReducer::new());
    }
    p
}
