//! Tail SpecifierReducer that classifies any remaining bare specifier.
//!
//! Runs last in [`compose_pipeline`](crate::compose::compose_pipeline). A bare
//! specifier (i.e. not relative) that names a workspace package is reported as
//! [`SpecifierResolution::Unresolved`] when the `workspaces` provision is on:
//! no earlier reducer found a file for it, and it is not third-party. Any other
//! bare specifier is assumed to be a third-party package and reported as
//! [`SpecifierResolution::External`]. Relative specifiers are passed through
//! as [`SpecifierResolution::Skip`] so the pipeline emits an `Unresolved`
//! placeholder edge and (when the relevant provision is off) an
//! `unresolved relative specifier` diagnostic, matching the behaviour before
//! this reducer existed.
//!
//! Centralising the decision here keeps earlier reducers ordering-independent:
//! [`WorkspaceReducer`](super::workspace::WorkspaceReducer) no longer has to
//! choose between `External` (which would shadow `TsconfigPaths`) and `Skip`
//! (which would otherwise leak `Unresolved` edges for genuine externals).
//!
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use std::path::Path;

use super::resolve_utils::{bare_package_name, is_relative_specifier};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Tail reducer that marks a remaining workspace package specifier as
/// [`SpecifierResolution::Unresolved`] and any other remaining bare specifier
/// as [`SpecifierResolution::External`].
#[derive(Debug)]
pub struct ExternalFallbackReducer;

impl ExternalFallbackReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ExternalFallbackReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for ExternalFallbackReducer {
    fn name(&self) -> &str {
        "ExternalFallback"
    }

    /// This reducer runs only when no earlier reducer found a file. A commit
    /// that adds the file must give an earlier reducer the chance to resolve
    /// the specifier, so a cached classification is valid only while no file
    /// changed. An exact manifest hit with a dirty tree is the exception.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::Global
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if is_relative_specifier(specifier) {
            return SpecifierResolution::Skip;
        }
        let package_name = bare_package_name(specifier);
        let workspaces_enabled = ctx.config.is_none_or(|config| config.resolve.workspaces);
        if workspaces_enabled && ctx.topology.find_by_name(package_name).is_some() {
            return SpecifierResolution::Unresolved;
        }
        SpecifierResolution::External {
            package_name: package_name.to_string(),
        }
    }
}
