//! SpecifierReducer for GitHub Actions virtual node and action file resolution.
//!
//! Resolves two kinds of specifiers produced by the GHA parser:
//!
//! 1. **Virtual node paths** (e.g., `.github/workflows/ci.yml#build`): resolved
//!    by checking whether a graph node with that exact path exists. These are
//!    produced by `needs:` declarations and reusable workflow `uses:` references.
//!
//! 2. **Root-relative action paths** (e.g., `.github/actions/mise/action.yml`):
//!    resolved by checking the graph's node set. These are produced by step-level
//!    `uses:` references to local composite actions.
//!
//! Both kinds of specifiers are root-relative paths without a `./` prefix. The
//! reducer only activates for specifiers starting with `.github/` to avoid
//! interfering with other language resolvers.

use std::path::Path;

use soll_core::FileId;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves GitHub Actions specifiers to graph nodes.
///
/// Handles both virtual node paths (`workflow#job`) and local action file
/// paths (`action.yml`). Only processes specifiers starting with `.github/`
/// to avoid false positives with other language resolvers.
///
/// Resolution is performed against the current graph's node set rather than
/// the file set, because virtual nodes (from `needs:`) are not real files
/// on disk — they only exist as nodes created by [`BaseGraphBuilder`]'s
/// virtual node expansion.
///
/// [`BaseGraphBuilder`]: crate::base_build::BaseGraphBuilder
#[derive(Debug)]
pub struct GhaReducer;

impl SpecifierReducer for GhaReducer {
    fn name(&self) -> &str {
        "Gha"
    }

    /// Returns [`CacheScope::FileLocal`] because resolution depends only on
    /// the specifier string and the graph's node set — no external data.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle specifiers that look like GHA paths.
        if !specifier.starts_with(".github/") {
            return SpecifierResolution::Skip;
        }

        // Intern the specifier and check if a node with that FileId exists.
        // This covers both virtual node paths (workflow#job) and real file
        // paths (action.yml) that were added to the graph by BaseGraphBuilder.
        let file_id = FileId::new(ctx.interner.intern(specifier));
        if ctx.graph.node(file_id).is_some() {
            return SpecifierResolution::Resolved { file_id };
        }

        // Fall through to let other reducers try (e.g., the file might be
        // discovered but not yet in the graph as a node).
        SpecifierResolution::Skip
    }
}
