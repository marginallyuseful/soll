//! SpecifierReducer that resolves bare package specifiers to workspace packages.
//!
//! Handles workspace package lookup, subpath exports, and entry point resolution
//! by delegating to the existing TypeScript resolver logic.
//!
//! Bare specifiers that don't resolve to a file of a workspace package return
//! [`Skip`], not [`External`], so later reducers (e.g. tsconfig `paths`) get a
//! chance to resolve them. The pipeline's tail [`ExternalFallbackReducer`] is
//! responsible for the final classification: a workspace package specifier
//! without a file is unresolved, any other bare specifier is external.
//!
//! [`Skip`]: crate::reducer::types::SpecifierResolution::Skip
//! [`External`]: crate::reducer::types::SpecifierResolution::External
//! [`ExternalFallbackReducer`]: crate::reducer::builtins::external_fallback::ExternalFallbackReducer

use std::path::Path;

use soll_resolver::typescript::{resolve_workspace_import, WorkspaceImport};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves bare package specifiers to workspace packages.
///
/// Skips relative specifiers (those starting with `./`, `../`, or `.`).
/// For bare specifiers like `"@scope/pkg"` or `"@scope/pkg/sub"`, looks up the
/// workspace topology to find the entry file or the subpath file. If the
/// specifier doesn't resolve to a file of a workspace package, returns
/// [`SpecifierResolution::Skip`] so downstream reducers (e.g. tsconfig `paths`)
/// can still try to resolve it.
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

        match resolve_workspace_import(
            specifier,
            ctx.topology,
            ctx.root,
            ctx.interner,
            ctx.vfs,
            ctx.file_set,
        ) {
            Some(WorkspaceImport::Source { file_id, .. }) => {
                SpecifierResolution::Resolved { file_id }
            }
            Some(WorkspaceImport::Missing(_)) | None => SpecifierResolution::Skip,
        }
    }
}
