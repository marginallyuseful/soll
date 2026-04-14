//! Tests for the reducer Pipeline executor.

use soll_core::annotations::Annotations;
use soll_graph::base_build::BaseGraphBuilder;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL_KEY};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::reducer::traits::{EnrichmentReducer, SpecifierReducer};
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use std::path::Path;

use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;

/// A test reducer that resolves relative specifiers by looking up in facts.
#[derive(Debug)]
struct SimpleResolver;

impl SpecifierReducer for SimpleResolver {
    fn name(&self) -> &str {
        "SimpleResolver"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if !specifier.starts_with("./") && !specifier.starts_with("../") {
            return SpecifierResolution::External {
                package_name: specifier.to_string(),
            };
        }
        // Resolve relative to from_file's directory
        let dir = from_file.parent().unwrap_or(Path::new(""));
        let target = dir.join(specifier.trim_start_matches("./"));
        let target_ts = format!("{}.ts", target.display());
        let target_path = Path::new(&target_ts);

        // Look for matching fact
        for (_fid, fact) in ctx.facts.iter() {
            if fact.path.as_str() == target_path.to_string_lossy().as_ref() {
                return SpecifierResolution::Resolved {
                    file_id: fact.file_id,
                };
            }
        }
        SpecifierResolution::Unresolved
    }
}

/// Enrichment reducer that sets is_barrel based on path.
#[derive(Debug)]
struct BarrelMarker;

impl EnrichmentReducer for BarrelMarker {
    fn name(&self) -> &str {
        "BarrelMarker"
    }

    fn enrich(&self, ctx: &mut ReducerContext<'_>) {
        // Collect file_ids first to avoid borrow conflict
        let barrel_ids: Vec<_> = ctx
            .graph
            .nodes()
            .filter(|n| n.path.as_str().contains("index."))
            .map(|n| n.file_id)
            .collect();

        for fid in barrel_ids {
            if let Some(node) = ctx.graph.node_mut(fid) {
                node.annotations.set(
                    BARREL_KEY,
                    &BarrelInfo {
                        has_star_export: false,
                    },
                );
            }
        }
    }
}

#[test]
fn pipeline_empty_pipeline_produces_no_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root: Path::new("/p"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/p/src/a.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );
    let mut graph = BaseGraphBuilder::build(&facts, &[], Path::new("/p"), &mut interner);

    let topology = WorkspaceTopology::empty();
    let pipeline = Pipeline::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut ReducerCache::new(),
    };
    pipeline.execute(&mut ctx, None);
    assert_eq!(graph.edge_count(), 0);
}

#[test]
fn pipeline_specifier_reducer_creates_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root: Path::new("/p"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/p/src/a.ts".into(), "/p/src/b.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );
    let mut graph = BaseGraphBuilder::build(&facts, &[], Path::new("/p"), &mut interner);

    let topology = WorkspaceTopology::empty();
    let pipeline = Pipeline::new().add_specifier_reducer(SimpleResolver);
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut ReducerCache::new(),
    };
    pipeline.execute(&mut ctx, None);
    assert!(graph.edge_count() > 0, "resolver should have created edges");
}

#[test]
fn pipeline_enrichment_reducer_modifies_nodes() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/index.ts", "export const x = 1;");

    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let registry = FactCollectorRegistry::new();
    let ctx = CollectFactsContext {
        root: Path::new("/p"),
        vfs: &fs,
        registry: &registry,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (facts, _profile, _sub_timing) = collect_facts(
        &["/p/src/index.ts".into()],
        &mut interner,
        &mut diag,
        &ctx,
        None,
    );
    let mut graph = BaseGraphBuilder::build(&facts, &[], Path::new("/p"), &mut interner);

    let topology = WorkspaceTopology::empty();
    let pipeline = Pipeline::new().add_enrichment_reducer(BarrelMarker);
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut ReducerCache::new(),
    };
    pipeline.execute(&mut ctx, None);

    let node = graph.nodes().next().unwrap();
    assert!(
        node.annotations.get::<BarrelInfo>(BARREL_KEY).is_some(),
        "BarrelMarker should have set barrel annotation"
    );
}

#[test]
fn pipeline_is_debug() {
    let p = Pipeline::new();
    assert!(!format!("{p:?}").is_empty());
}
