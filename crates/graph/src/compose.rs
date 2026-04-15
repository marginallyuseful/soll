//! Config-driven pipeline composition.
//!
//! [`compose_pipeline`] builds a [`Pipeline`] from a [`SollConfig`],
//! conditionally including reducers based on the config's feature flags.
//! This replaces the hardcoded pipeline construction in `FactsPipelineBuilder::build()`.

use soll_core::config::SollConfig;

use crate::reducer::builtins::barrel_classifier::BarrelClassifierReducer;
use crate::reducer::builtins::bun_config::BunConfigReducer;
use crate::reducer::builtins::exact_match::ExactMatchReducer;
use crate::reducer::builtins::extension_probe::ExtensionProbeReducer;
use crate::reducer::builtins::file_relative::FileRelativeReducer;
use crate::reducer::builtins::gha::GhaReducer;
use crate::reducer::builtins::jest_config::JestConfigReducer;
use crate::reducer::builtins::kotlin::KotlinReducer;
use crate::reducer::builtins::package_manager::PackageManagerReducer;
use crate::reducer::builtins::php::PhpReducer;
use crate::reducer::builtins::rust::RustReducer;
use crate::reducer::builtins::rust_test_filter::RustTestFilterEnricher;
use crate::reducer::builtins::tsconfig_paths::TsconfigPathsReducer;
use crate::reducer::builtins::vitest_alias::VitestAliasReducer;
use crate::reducer::builtins::vitest_config::VitestConfigReducer;
use crate::reducer::builtins::workspace::WorkspaceReducer;
use crate::reducer::pipeline::Pipeline;

/// Builds a reducer [`Pipeline`] from a [`SollConfig`].
///
/// Pipeline ordering for specifier reducers:
/// 1. **Always**: [`KotlinReducer`] — Kotlin package-qualified imports
/// 2. **Always**: [`PhpReducer`] — PHP namespace-qualified imports
/// 3. **Always**: [`RustReducer`] — Rust module-path imports
/// 4. **Always**: [`GhaReducer`] — GitHub Actions virtual node + action file resolution
/// 5. **Always**: [`ExactMatchReducer`] — root-relative, fully-specified lookups
/// 6. If `resolve.file_relative`: [`FileRelativeReducer`] — file-relative, fully-specified
/// 7. If `resolve.file_relative`: [`ExtensionProbeReducer`] — file-relative with extension probing
/// 8. If `resolve.package_manager`: [`PackageManagerReducer`] — lockfile-validated bare specifiers
/// 9. **Always**: [`VitestAliasReducer`] — Vitest alias resolution from facts (before workspace/external classification)
/// 10. If `resolve.workspaces`: [`WorkspaceReducer`] — workspace package specifiers
/// 11. If `resolve.tsconfig_paths`: [`TsconfigPathsReducer`] — tsconfig paths alias resolution
///
/// Graph reducers (always-on, run after specifier resolution):
/// - [`JestConfigReducer`] — wires Jest config files, presets, and test files
///   into the graph. No-op when no `"jest_config"` annotations exist.
/// - [`VitestConfigReducer`] — wires Vitest config files, setup files,
///   workspace projects, and test file matching into the graph. No-op when no
///   `"vitest_config"` annotations exist.
/// - [`BunConfigReducer`] — wires Bun bunfig.toml, preload scripts, env files,
///   and test files into the graph. No-op when no `"bun_config"` annotations exist.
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
pub fn compose_pipeline(config: &SollConfig) -> Pipeline {
    // ExactMatchReducer is always present — it handles the core ideal case.
    // KotlinReducer is always present — it handles .kt file imports and skips non-Kotlin.
    // PhpReducer is always present — it handles .php file imports and skips non-PHP.
    // RustReducer is always present — it handles .rs file imports and skips non-Rust.
    // GhaReducer is always present — it handles .github/ virtual node + action paths.
    let mut p = Pipeline::new()
        .add_specifier_reducer(KotlinReducer::new())
        .add_specifier_reducer(PhpReducer::new())
        .add_specifier_reducer(RustReducer::new())
        .add_specifier_reducer(GhaReducer)
        .add_specifier_reducer(ExactMatchReducer);
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(FileRelativeReducer);
        p = p.add_specifier_reducer(ExtensionProbeReducer::new());
    }
    if config.resolve.package_manager {
        p = p.add_specifier_reducer(PackageManagerReducer::new());
    }
    // VitestAliasReducer is always present — it reads vitest_config facts
    // directly and is a no-op when none exist. Positioned before
    // WorkspaceReducer so Vitest aliases resolve before bare specifiers are
    // classified as external packages.
    p = p.add_specifier_reducer(VitestAliasReducer);
    if config.resolve.workspaces {
        p = p.add_specifier_reducer(WorkspaceReducer::new());
    }
    if config.resolve.tsconfig_paths {
        p = p.add_specifier_reducer(TsconfigPathsReducer::new());
    }
    // Graph reducers — always-on, run after specifier resolution.
    p = p.add_graph_reducer(JestConfigReducer::new());
    // VitestConfigReducer wires Vitest config files, setup files, workspace
    // projects, and test file matching into the graph. No-op when no
    // `"vitest_config"` annotations exist.
    p = p.add_graph_reducer(VitestConfigReducer::new());
    p = p.add_graph_reducer(BunConfigReducer::new());
    if config.analysis.barrels {
        p = p.add_enrichment_reducer(BarrelClassifierReducer::new());
    }
    if config.analysis.rust_test_filters {
        p = p.add_enrichment_reducer(RustTestFilterEnricher::new());
    }
    p
}
