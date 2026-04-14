//! Tests for re-export edge creation in the Pipeline specifier-resolution phase.
//!
//! Re-export statements (`export { a } from './a'`, `export * from './a'`,
//! `export * as A from './a'`) create edges in the same way as import statements.
//! These tests verify that the pipeline's specifier phase handles all three
//! re-export shapes and produces the expected `FileEdge`s.

use std::path::Path;

use soll_core::{DiagnosticBag, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::collection::{collect_facts, CollectFactsContext};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::base_build::BaseGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::reducer::traits::SpecifierReducer;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};

/// A test resolver that handles relative specifiers by looking them up in facts.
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
        let dir = from_file.parent().unwrap_or(Path::new(""));
        let target = dir.join(specifier.trim_start_matches("./"));
        let target_ts = format!("{}.ts", target.display());
        let target_path = Path::new(&target_ts);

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

#[test]
fn reexport_pipeline_named_reexport_creates_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/index.ts", "export { a } from './a';");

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
    let (facts, _profile, _timing) = collect_facts(
        &["/p/src/a.ts".into(), "/p/src/index.ts".into()],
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

    assert!(
        graph.edge_count() > 0,
        "named re-export should create at least one edge"
    );
}

#[test]
fn reexport_pipeline_wildcard_reexport_creates_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/index.ts", "export * from './a';");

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
    let (facts, _profile, _timing) = collect_facts(
        &["/p/src/a.ts".into(), "/p/src/index.ts".into()],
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

    assert!(
        graph.edge_count() > 0,
        "wildcard re-export should create at least one edge"
    );
}

#[test]
fn reexport_pipeline_namespace_reexport_creates_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/index.ts", "export * as A from './a';");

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
    let (facts, _profile, _timing) = collect_facts(
        &["/p/src/a.ts".into(), "/p/src/index.ts".into()],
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

    assert!(
        graph.edge_count() > 0,
        "namespace re-export should create at least one edge"
    );
}

#[test]
fn reexport_pipeline_type_only_reexport_creates_type_only_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export type T = string;");
    fs.add_file("/p/src/index.ts", "export type { T } from './a';");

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
    let (facts, _profile, _timing) = collect_facts(
        &["/p/src/a.ts".into(), "/p/src/index.ts".into()],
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

    let index_fact = facts
        .iter()
        .find(|(_, f)| f.path.as_str().contains("index"))
        .map(|(_, f)| f)
        .expect("index.ts fact should exist");

    let edges: Vec<_> = graph.imports(index_fact.file_id).collect();
    assert!(
        !edges.is_empty(),
        "type-only re-export should create at least one edge"
    );
    assert!(
        edges.iter().all(|e| e.is_type_only),
        "all edges from index.ts should be type-only"
    );
}

#[test]
fn reexport_pipeline_mixed_import_and_reexport() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/b.ts", "export const y = 2;");
    fs.add_file(
        "/p/src/index.ts",
        "import { x } from './a';\nexport { y } from './b';",
    );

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
    let (facts, _profile, _timing) = collect_facts(
        &[
            "/p/src/a.ts".into(),
            "/p/src/b.ts".into(),
            "/p/src/index.ts".into(),
        ],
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

    let index_fact = facts
        .iter()
        .find(|(_, f)| f.path.as_str().contains("index"))
        .map(|(_, f)| f)
        .expect("index.ts fact should exist");

    assert_eq!(
        graph.import_count(index_fact.file_id),
        2,
        "index.ts should have edges to both a.ts (import) and b.ts (re-export)"
    );
}
