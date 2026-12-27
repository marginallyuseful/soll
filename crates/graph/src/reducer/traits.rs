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

use soll_core::FileId;

use super::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves a single import specifier to a file, external package, or nothing.
///
/// Multiple `SpecifierReducer`s are tried in order by the pipeline; the first
/// non-[`SpecifierResolution::Skip`] result wins. Return `Skip` when this
/// reducer does not handle the given specifier kind (e.g. a workspace reducer
/// skipping relative paths).
pub trait SpecifierReducer: std::fmt::Debug {
    /// Returns the human-readable name of this reducer for timing output.
    ///
    /// The name appears in the `specifierReducers.items[].name` field of the
    /// JSON timing envelope. Use a short PascalCase identifier (e.g. `"ExtensionProbe"`).
    fn name(&self) -> &str;

    /// Declares the caching scope for this reducer's resolution results.
    ///
    /// The default is [`CacheScope::Global`], which is always safe but
    /// conservative. Override to [`CacheScope::FileLocal`] when the
    /// reducer's resolution depends only on `(from_file, specifier, file_set)`
    /// and never reads other files' content or out-of-band data.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::Global
    }

    fn resolves_per_importing_file(&self, _from_file: &Path) -> bool {
        false
    }

    fn adds_edges_beside_any_resolution(&self) -> bool {
        false
    }

    /// Attempt to resolve `specifier` imported from `from_file`.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution;

    fn extra_resolutions(
        &self,
        _specifier: &str,
        _from_file: &Path,
        _ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        Vec::new()
    }

    /// Whether the edge for a resolved specifier also needs the unresolved
    /// edge that an earlier release gave it.
    fn keeps_unresolved_edge(
        &self,
        _specifier: &str,
        _from_file: &Path,
        _ctx: &mut ReducerContext<'_>,
    ) -> bool {
        false
    }
}

/// Transforms the graph as a whole (e.g. cycle breaking, barrel collapsing).
///
/// `GraphReducer`s run after all specifier reducers have resolved edges.
/// They receive the full graph and may add, remove, or modify edges and nodes.
pub trait GraphReducer: std::fmt::Debug {
    /// Returns the human-readable name of this reducer for timing output.
    ///
    /// The name appears in the `graphReducers.items[].name` field of the
    /// JSON timing envelope. Use a short PascalCase identifier.
    fn name(&self) -> &str;

    fn input_snapshots(&self) -> &'static [&'static str] {
        &[]
    }

    /// Apply this reducer's transformation to the graph.
    fn reduce(&self, ctx: &mut ReducerContext<'_>);
}

/// Enriches nodes/edges with metadata (e.g. content hashes, test classification).
///
/// `EnrichmentReducer`s run last in the pipeline, after the graph structure is
/// finalized. They read from facts and write metadata to graph nodes/edges.
pub trait EnrichmentReducer: std::fmt::Debug {
    /// Returns the human-readable name of this reducer for timing output.
    ///
    /// The name appears in the `enrichmentReducers.items[].name` field of the
    /// JSON timing envelope. Use a short PascalCase identifier (e.g. `"TestClassifier"`).
    fn name(&self) -> &str;

    /// Enrich the graph with this reducer's metadata.
    fn enrich(&self, ctx: &mut ReducerContext<'_>);
}
