//! Tests for reducer traits — verifies they can be implemented and used.

use filescope_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use filescope_graph::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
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

#[test]
fn specifier_reducer_default_cache_scope_is_global() {
    let reducer = NoopSpecifierReducer;
    assert_eq!(reducer.cache_scope(), CacheScope::Global);
}

#[test]
fn exact_match_is_file_local() {
    use filescope_graph::reducer::builtins::exact_match::ExactMatchReducer;
    assert_eq!(ExactMatchReducer.cache_scope(), CacheScope::FileLocal);
}

#[test]
fn file_relative_is_file_local() {
    use filescope_graph::reducer::builtins::file_relative::FileRelativeReducer;
    assert_eq!(FileRelativeReducer.cache_scope(), CacheScope::FileLocal);
}

#[test]
fn extension_probe_is_file_local() {
    use filescope_graph::reducer::builtins::extension_probe::ExtensionProbeReducer;
    assert_eq!(
        ExtensionProbeReducer::new().cache_scope(),
        CacheScope::FileLocal
    );
}

#[test]
fn workspace_is_topology_dependent() {
    use filescope_graph::reducer::builtins::workspace::WorkspaceReducer;
    assert_eq!(
        WorkspaceReducer::new().cache_scope(),
        CacheScope::TopologyDependent
    );
}
