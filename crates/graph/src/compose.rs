//! Config-driven pipeline composition.
//!
//! [`compose_pipeline`] builds a [`Pipeline`] from a [`FilescopeConfig`],
//! conditionally including reducers based on the config's feature flags.
//! This replaces the hardcoded pipeline construction in `FactsPipelineBuilder::build()`.

use filescope_core::config::FilescopeConfig;

use crate::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use crate::reducer::builtins::exact_match::ExactMatchReducer;
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::file_relative::FileRelativeReducer;
use crate::reducer::builtins::kotlin::KotlinReducer;
use crate::reducer::builtins::package_manager::PackageManagerReducer;
use crate::reducer::builtins::php::PhpReducer;
use crate::reducer::builtins::tsconfig_paths::TsconfigPathsReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::Pipeline;

/// Builds a reducer [`Pipeline`] from a [`FilescopeConfig`].
///
/// Pipeline ordering for specifier reducers:
/// 1. **Always**: [`ExactMatchReducer`] — root-relative, fully-specified lookups
/// 2. If `resolve.file_relative`: [`FileRelativeReducer`] — file-relative, fully-specified
/// 3. If `resolve.file_relative`: [`ExtensionProbeReducer`] — file-relative with extension probing
/// 4. If `resolve.package_manager`: [`PackageManagerReducer`] — lockfile-validated bare specifiers
/// 5. If `resolve.workspaces`: [`WorkspaceReducer`] — workspace package specifiers
/// 6. If `resolve.tsconfig_paths`: [`TsconfigPathsReducer`] — tsconfig paths alias resolution
///
/// Enrichment reducers:
/// - If `analysis.barrels`: [`BarrelClassifierReducer`]
///
/// The `PackageManagerReducer` is added before `WorkspaceReducer` so that
/// lockfile-known packages are resolved as `External` before the workspace
/// reducer attempts workspace-level resolution. The reducer lazily loads the
/// lockfile from `ctx.root` / `ctx.vfs` on first use.
///
/// When a flag is `false`, the corresponding reducer is omitted entirely,
/// saving both setup and per-specifier dispatch costs.
pub fn compose_pipeline(config: &FilescopeConfig) -> Pipeline {
    // ExactMatchReducer is always present — it handles the core ideal case.
    // KotlinReducer is always present — it handles .kt file imports and skips non-Kotlin.
    // PhpReducer is always present — it handles .php file imports and skips non-PHP.
    let mut p = Pipeline::new()
        .add_specifier_reducer(KotlinReducer::new())
        .add_specifier_reducer(PhpReducer::new())
        .add_specifier_reducer(ExactMatchReducer);
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(FileRelativeReducer);
        p = p.add_specifier_reducer(ExtensionProbeReducer::new());
    }
    if config.resolve.package_manager {
        p = p.add_specifier_reducer(PackageManagerReducer::new());
    }
    if config.resolve.workspaces {
        p = p.add_specifier_reducer(WorkspaceReducer::new());
    }
    if config.resolve.tsconfig_paths {
        p = p.add_specifier_reducer(TsconfigPathsReducer::new());
    }
    if config.analysis.barrels {
        p = p.add_enrichment_reducer(BarrelClassifierReducer::new());
    }
    p
}
