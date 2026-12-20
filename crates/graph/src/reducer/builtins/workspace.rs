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

use std::cell::RefCell;
use std::path::Path;

use soll_resolver::typescript::{
    resolve_workspace_import_with_manifests, PackageManifests, WorkspaceImport,
};

use crate::reducer::builtins::resolve_utils::is_script_file;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves bare package specifiers to workspace packages.
///
/// Skips each import of a script file: the TypeScript replay resolves those.
/// Skips relative specifiers (those starting with `./`, `../`, or `.`).
/// For bare specifiers like `"@scope/pkg"` or `"@scope/pkg/sub"`, looks up the
/// workspace topology to find the entry file or the subpath file. If the
/// specifier doesn't resolve to a file of a workspace package, returns
/// [`SpecifierResolution::Skip`] so downstream reducers (e.g. tsconfig `paths`)
/// can still try to resolve it.
#[derive(Debug, Default)]
pub struct WorkspaceReducer {
    manifests_of_this_run: RefCell<PackageManifests>,
}

impl WorkspaceReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self::default()
    }
}

impl SpecifierReducer for WorkspaceReducer {
    fn name(&self) -> &str {
        "Workspace"
    }

    /// Workspace package resolution depends on the workspace topology and on
    /// the discovered file set: subpath probing, the exact-target rule and the
    /// source-entry fallbacks all ask which files exist. A commit that adds,
    /// moves or deletes a file can change the result without a `package.json`
    /// change, so a cached result is valid only while no file changed. An exact
    /// manifest hit with a dirty tree is the exception.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::Global
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if is_script_file(from_file) {
            return SpecifierResolution::Skip;
        }
        // Skip relative specifiers — those are handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        match resolve_workspace_import_with_manifests(
            specifier,
            ctx.topology,
            ctx.root,
            ctx.interner,
            ctx.vfs,
            ctx.file_set,
            &mut self.manifests_of_this_run.borrow_mut(),
        ) {
            Some(WorkspaceImport::Source { file_id, .. }) => {
                SpecifierResolution::Resolved { file_id }
            }
            Some(WorkspaceImport::Missing(_)) | None => SpecifierResolution::Skip,
        }
    }
}
