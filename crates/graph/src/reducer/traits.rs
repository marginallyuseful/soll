//! Reducer trait definitions — the extension points of the pipeline.
//!
//! Three trait families define the reducer contract:
//!
//! - [`SpecifierReducer`] — resolves a single import specifier to a file or package.
//! - [`GraphReducer`] — transforms the graph as a whole.
//! - [`EnrichmentReducer`] — enriches nodes/edges with metadata.
//!
//! All traits require `Debug` so the pipeline can log which reducers ran.

use std::path::Path;

use super::types::{ReducerContext, SpecifierResolution};

/// Resolves a single import specifier to a file, external package, or nothing.
///
/// Multiple `SpecifierReducer`s are tried in order by the pipeline; the first
/// non-[`SpecifierResolution::Skip`] result wins. Return `Skip` when this
/// reducer does not handle the given specifier kind (e.g. a workspace reducer
/// skipping relative paths).
pub trait SpecifierReducer: std::fmt::Debug {
    /// Attempt to resolve `specifier` imported from `from_file`.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution;
}

/// Transforms the graph as a whole (e.g. cycle breaking, barrel collapsing).
///
/// `GraphReducer`s run after all specifier reducers have resolved edges.
/// They receive the full graph and may add, remove, or modify edges and nodes.
pub trait GraphReducer: std::fmt::Debug {
    /// Apply this reducer's transformation to the graph.
    fn reduce(&self, ctx: &mut ReducerContext<'_>);
}

/// Enriches nodes/edges with metadata (e.g. content hashes, test classification).
///
/// `EnrichmentReducer`s run last in the pipeline, after the graph structure is
/// finalized. They read from facts and write metadata to graph nodes/edges.
pub trait EnrichmentReducer: std::fmt::Debug {
    /// Enrich the graph with this reducer's metadata.
    fn enrich(&self, ctx: &mut ReducerContext<'_>);
}
