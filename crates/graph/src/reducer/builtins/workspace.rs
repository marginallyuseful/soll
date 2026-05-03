//! SpecifierReducer that resolves bare package specifiers to workspace packages.
//!
//! Handles workspace package lookup, subpath exports, and entry point resolution
//! by delegating to the existing TypeScript resolver logic.
//!
//! Bare specifiers that don't match any workspace package return [`Skip`], not
//! [`External`], so later reducers (e.g. tsconfig `paths`) get a chance to
//! resolve them. The pipeline's tail [`ExternalFallbackReducer`] is responsible
//! for the final "unknown bare specifier ⇒ external" classification.
//!
//! [`Skip`]: crate::reducer::types::SpecifierResolution::Skip
//! [`External`]: crate::reducer::types::SpecifierResolution::External
//! [`ExternalFallbackReducer`]: crate::reducer::builtins::external_fallback::ExternalFallbackReducer

use std::path::Path;

use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::typescript::resolve_workspace_package;

use super::resolve_utils::bare_package_name;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves bare package specifiers to workspace packages.
///
/// Skips relative specifiers (those starting with `./`, `../`, or `.`).
/// For bare specifiers like `"@scope/pkg"` or `"utils"`, looks up the
/// workspace topology to find a matching package. If the specifier doesn't
/// match any workspace package, returns [`SpecifierResolution::Skip`] so
/// downstream reducers (e.g. tsconfig `paths`) can still try to resolve it.
#[derive(Debug)]
pub struct WorkspaceReducer;

impl WorkspaceReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for WorkspaceReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for WorkspaceReducer {
    fn name(&self) -> &str {
        "Workspace"
    }

    /// Workspace package resolution depends on workspace topology (package.json
    /// files and their declared names/exports), not on individual source file
    /// contents. Results are safe to reuse across source-only changes and must
    /// only be discarded when the topology invalidation key changes.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::TopologyDependent
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Skip relative specifiers — those are handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        let pkg_name = bare_package_name(specifier);

        match resolve_workspace_package(pkg_name, ctx.topology, ctx.vfs) {
            Some(resolved_path) => {
                if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
                    let file_id = FileId::from_root_relative(&rel, ctx.interner);
                    SpecifierResolution::Resolved { file_id }
                } else {
                    SpecifierResolution::Unresolved
                }
            }
            // Not a workspace package — let later reducers (e.g. TsconfigPaths) try.
            // Final external classification is the ExternalFallbackReducer's job.
            None => SpecifierResolution::Skip,
        }
    }
}
