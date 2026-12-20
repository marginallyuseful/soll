use soll_core::annotations::{AnnotationKey, Annotations};
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::css_pipeline::{CSS_PIPELINE_CONFIG_KEY, CSS_PIPELINE_CONFIG_VALUE};
use soll_facts::custom::playwright_config::{
    PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE, PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
};
use soll_facts::custom::vite_config::{VITE_CONFIG_KEY, VITE_CONFIG_VALUE};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::builtins::css_pipeline::CssPipelineReducer;
use soll_graph::reducer::builtins::playwright_config::PlaywrightConfigReducer;
use soll_graph::reducer::builtins::vite_config::ViteConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

const COUNT: usize = 24;

type Marker = (&'static AnnotationKey<String>, &'static str);

fn add_node(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    path: &str,
    marker: Option<Marker>,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    if let Some((key, value)) = marker {
        annotations.set(key, &value.to_owned());
    }
    graph.add_node(FileNode {
        file_id,
        path: rpath,
        annotations,
    });
    file_id
}

fn add_edge(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
}

fn edge_paths(graph: &ImportGraph, interner: &Interner) -> Vec<(String, String)> {
    graph
        .edge_arena()
        .iter()
        .map(|e| {
            (
                e.from.resolve(interner).to_owned(),
                e.to.resolve(interner).to_owned(),
            )
        })
        .collect()
}

fn reduce(reducer: &dyn GraphReducer, graph: &mut ImportGraph, interner: &mut Interner) {
    let root = tempfile::tempdir().expect("tempdir");
    let facts = FactsMap::new();
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let mut ctx = ReducerContext {
        graph,
        facts: &facts,
        interner,
        vfs: &fs,
        root: root.path(),
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.reduce(&mut ctx);
}

fn chunk_marker() -> Marker {
    (&CHUNK_KIND_KEY, CHUNK_KIND_VALUE)
}

fn edges_of_chunk_reducer(
    reducer: &dyn GraphReducer,
    config_marker: Marker,
) -> Vec<(String, String)> {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    for i in 0..COUNT {
        add_node(
            &mut graph,
            &mut interner,
            &format!("dist/chunk-{i:02}.js"),
            Some(chunk_marker()),
        );
    }
    for i in 0..3 {
        add_node(
            &mut graph,
            &mut interner,
            &format!("config-{i}.ts"),
            Some(config_marker),
        );
    }
    reduce(reducer, &mut graph, &mut interner);
    edge_paths(&graph, &interner)
}

fn assert_same(first: Vec<(String, String)>, second: Vec<(String, String)>) {
    assert!(!first.is_empty(), "the reducer added no edge");
    assert!(first == second, "the edge order differs between two builds");
}

#[test]
fn the_vite_config_reducer_adds_edges_in_the_same_order_for_two_builds() {
    let marker: Marker = (&VITE_CONFIG_KEY, VITE_CONFIG_VALUE);
    let reducer = ViteConfigReducer::new();

    assert_same(
        edges_of_chunk_reducer(&reducer, marker),
        edges_of_chunk_reducer(&reducer, marker),
    );
}

#[test]
fn the_css_pipeline_reducer_adds_edges_in_the_same_order_for_two_builds() {
    let marker: Marker = (&CSS_PIPELINE_CONFIG_KEY, CSS_PIPELINE_CONFIG_VALUE);
    let reducer = CssPipelineReducer::new();

    assert_same(
        edges_of_chunk_reducer(&reducer, marker),
        edges_of_chunk_reducer(&reducer, marker),
    );
}

fn playwright_edges() -> Vec<(String, String)> {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let chunk = add_node(
        &mut graph,
        &mut interner,
        "dist/chunk.js",
        Some(chunk_marker()),
    );
    add_node(
        &mut graph,
        &mut interner,
        "playwright.config.ts",
        Some((&PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE)),
    );
    add_node(
        &mut graph,
        &mut interner,
        "global-setup.ts",
        Some((&PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE)),
    );
    for i in 0..COUNT {
        let test = add_node(
            &mut graph,
            &mut interner,
            &format!("e2e/spec-{i:02}.ts"),
            None,
        );
        add_edge(&mut graph, test, chunk);
    }
    reduce(&PlaywrightConfigReducer::new(), &mut graph, &mut interner);
    edge_paths(&graph, &interner)
}

#[test]
fn the_playwright_config_reducer_adds_edges_in_the_same_order_for_two_builds() {
    assert_same(playwright_edges(), playwright_edges());
}
