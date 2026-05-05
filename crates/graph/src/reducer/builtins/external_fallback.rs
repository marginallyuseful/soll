//! Tail SpecifierReducer that classifies any remaining bare specifier as external.
//!
//! Runs last in [`compose_pipeline`](crate::compose::compose_pipeline). Any
//! bare specifier (i.e. not relative) that no earlier reducer has resolved is
//! assumed to be a third-party package and reported as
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

/// Tail reducer that marks any remaining bare specifier as
/// [`SpecifierResolution::External`].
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

    /// External classification depends only on the specifier string and the
    /// fact that no other reducer matched it. Cacheable per-file.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        _ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if is_relative_specifier(specifier) {
            return SpecifierResolution::Skip;
        }
        SpecifierResolution::External {
            package_name: bare_package_name(specifier).to_string(),
        }
    }
}
