//! Tests for reducer traits — verifies they can be implemented and used.

use filescope_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use filescope_graph::reducer::types::{ReducerContext, SpecifierResolution};
use std::path::Path;

/// A no-op specifier reducer for testing.
#[derive(Debug)]
struct NoopSpecifierReducer;

impl SpecifierReducer for NoopSpecifierReducer {
    fn name(&self) -> &str {
        "NoopSpecifier"
    }

    fn resolve_specifier(
        &self,
        _specifier: &str,
        _from_file: &Path,
        _ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        SpecifierResolution::Skip
    }
}

/// A no-op graph reducer for testing.
#[derive(Debug)]
struct NoopGraphReducer;

impl GraphReducer for NoopGraphReducer {
    fn name(&self) -> &str {
        "NoopGraph"
    }

    fn reduce(&self, _ctx: &mut ReducerContext<'_>) {}
}

/// A no-op enrichment reducer for testing.
#[derive(Debug)]
struct NoopEnrichmentReducer;

impl EnrichmentReducer for NoopEnrichmentReducer {
    fn name(&self) -> &str {
        "NoopEnrichment"
    }

    fn enrich(&self, _ctx: &mut ReducerContext<'_>) {}
}

#[test]
fn reducer_traits_specifier_reducer_is_implementable() {
    let r = NoopSpecifierReducer;
    let _debug = format!("{r:?}");
}

#[test]
fn reducer_traits_graph_reducer_is_implementable() {
    let r = NoopGraphReducer;
    let _debug = format!("{r:?}");
}

#[test]
fn reducer_traits_enrichment_reducer_is_implementable() {
    let r = NoopEnrichmentReducer;
    let _debug = format!("{r:?}");
}
