use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::annotations::{AnnotationKey, Annotations};
use soll_core::path::RootRelativePath;
use soll_core::vfs::{OsFs, Vfs};
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::bun_config::{BunTestConfig, BUN_CONFIG};
use soll_facts::custom::css_pipeline::{CSS_PIPELINE_CONFIG_KEY, CSS_PIPELINE_CONFIG_VALUE};
use soll_facts::custom::jest_config::JEST_CONFIG;
use soll_facts::custom::playwright_config::{
    PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE, PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
};
use soll_facts::custom::tsconfig_dep::{
    TSCONFIG_DEP_KEY, TSCONFIG_DEP_VALUE, TSCONFIG_EXTENDS_KEY,
};
use soll_facts::custom::vite_config::{VITE_CONFIG_KEY, VITE_CONFIG_VALUE};
use soll_facts::custom::vitest_config::{VITEST_CONFIG, VITEST_WORKSPACE};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::bun_config::BunConfigReducer;
use soll_graph::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::builtins::css_pipeline::CssPipelineReducer;
use soll_graph::reducer::builtins::jest_config::JestConfigReducer;
use soll_graph::reducer::builtins::playwright_config::PlaywrightConfigReducer;
use soll_graph::reducer::builtins::tsconfig_dep::TsconfigDepReducer;
use soll_graph::reducer::builtins::vite_config::ViteConfigReducer;
use soll_graph::reducer::builtins::vitest_config::VitestConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_jest_config::types::JestConfig;
use soll_parser::types::ParsedFile;
use soll_vitest_config::types::{VitestConfig, VitestWorkspace};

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

struct Inputs<'a> {
    root: &'a Path,
    facts: &'a FactsMap,
    vfs: &'a dyn Vfs,
    file_set: Option<&'a FxHashSet<String>>,
}

fn reduce_with(
    reducer: &dyn GraphReducer,
    graph: &mut ImportGraph,
    interner: &mut Interner,
    inputs: &Inputs<'_>,
) {
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let topology = WorkspaceTopology::empty();
    let mut ctx = ReducerContext {
        graph,
        facts: inputs.facts,
        interner,
        vfs: inputs.vfs,
        root: inputs.root,
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: inputs.file_set,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.reduce(&mut ctx);
}

fn reduce(reducer: &dyn GraphReducer, graph: &mut ImportGraph, interner: &mut Interner) {
    let root = tempfile::tempdir().expect("tempdir");
    let facts = FactsMap::new();
    let fs = MemoryFs::new();
    let inputs = Inputs {
        root: root.path(),
        facts: &facts,
        vfs: &fs,
        file_set: None,
    };
    reduce_with(reducer, graph, interner, &inputs);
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

fn fact_with(path: &str, interner: &mut Interner, annotations: Annotations) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::JavaScript,
        ),
        content_hash: ContentHash::from_bytes(b"test"),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations,
    }
}

fn test_files_edges(
    reducer: &dyn GraphReducer,
    config_path: &str,
    set_config: impl FnOnce(&mut Annotations),
) -> Vec<(String, String)> {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut annotations = Annotations::new();
    set_config(&mut annotations);
    facts.insert(fact_with(config_path, &mut interner, annotations));
    add_node(&mut graph, &mut interner, config_path, None);
    for i in 0..COUNT {
        add_node(
            &mut graph,
            &mut interner,
            &format!("src/spec-{i:02}.test.ts"),
            None,
        );
    }
    let root = tempfile::tempdir().expect("tempdir");
    let fs = MemoryFs::new();
    let inputs = Inputs {
        root: root.path(),
        facts: &facts,
        vfs: &fs,
        file_set: None,
    };
    reduce_with(reducer, &mut graph, &mut interner, &inputs);
    edge_paths(&graph, &interner)
}

fn jest_edges() -> Vec<(String, String)> {
    let config = JestConfig {
        file_refs: vec![],
        test_match: vec!["**/*.test.ts".to_owned()],
        test_path_ignore_patterns: vec![],
        skipped: vec![],
    };
    test_files_edges(&JestConfigReducer::new(), "jest.config.js", |annotations| {
        annotations.set(&JEST_CONFIG, &config);
    })
}

#[test]
fn the_jest_config_reducer_adds_edges_in_the_same_order_for_two_builds() {
    assert_same(jest_edges(), jest_edges());
}

fn bun_edges() -> Vec<(String, String)> {
    let config = BunTestConfig {
        preload: vec![],
        root: None,
        path_ignore_patterns: vec![],
    };
    test_files_edges(&BunConfigReducer::new(), "bunfig.toml", |annotations| {
        annotations.set(&BUN_CONFIG, &config);
    })
}

#[test]
fn the_bun_config_reducer_adds_edges_in_the_same_order_for_two_builds() {
    assert_same(bun_edges(), bun_edges());
}

fn default_vitest_config() -> VitestConfig {
    VitestConfig {
        file_refs: vec![],
        include: vec!["**/*.test.ts".to_owned()],
        exclude: vec![],
        include_source: vec![],
        benchmark_include: vec![],
        benchmark_exclude: vec![],
        typecheck_include: vec![],
        typecheck_exclude: vec![],
        resolve_aliases: vec![],
        test_aliases: vec![],
        projects: vec![],
        skipped: vec![],
        scope_uncertain: false,
    }
}

fn vitest_edges() -> Vec<(String, String)> {
    let config = default_vitest_config();
    test_files_edges(
        &VitestConfigReducer::new(),
        "vitest.config.ts",
        |annotations| {
            annotations.set(&VITEST_CONFIG, &config);
        },
    )
}

#[test]
fn the_vitest_config_reducer_adds_edges_in_the_same_order_for_two_builds() {
    assert_same(vitest_edges(), vitest_edges());
}

fn vitest_workspace_edges(file_set: &FxHashSet<String>) -> Vec<(String, String)> {
    let workspace = VitestWorkspace {
        project_globs: vec!["packages/*".to_owned()],
        inline_projects: vec![],
        skipped: vec![],
    };
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut annotations = Annotations::new();
    annotations.set(&VITEST_WORKSPACE, &workspace);
    facts.insert(fact_with("vitest.workspace.ts", &mut interner, annotations));
    add_node(&mut graph, &mut interner, "vitest.workspace.ts", None);
    let root = tempfile::tempdir().expect("tempdir");
    let fs = MemoryFs::new();
    let inputs = Inputs {
        root: root.path(),
        facts: &facts,
        vfs: &fs,
        file_set: Some(file_set),
    };
    reduce_with(
        &VitestConfigReducer::new(),
        &mut graph,
        &mut interner,
        &inputs,
    );
    edge_paths(&graph, &interner)
}

fn workspace_file_set(ascending: bool) -> FxHashSet<String> {
    let mut paths: Vec<String> = (0..COUNT)
        .map(|i| format!("packages/pkg-{i:02}/vitest.config.ts"))
        .collect();
    if !ascending {
        paths.reverse();
    }
    let mut file_set =
        FxHashSet::with_capacity_and_hasher(if ascending { 0 } else { 1024 }, Default::default());
    file_set.insert("vitest.workspace.ts".to_owned());
    file_set.extend(paths);
    file_set
}

#[test]
fn the_vitest_workspace_expansion_adds_edges_in_the_same_order_for_two_file_sets() {
    assert_same(
        vitest_workspace_edges(&workspace_file_set(true)),
        vitest_workspace_edges(&workspace_file_set(false)),
    );
}

fn tsconfig_edges() -> Vec<(String, String)> {
    let root = tempfile::tempdir().expect("tempdir");
    std::fs::write(
        root.path().join("tsconfig.base.json"),
        r#"{ "compilerOptions": {} }"#,
    )
    .expect("write base tsconfig");
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let mut base = Annotations::new();
    base.set(&TSCONFIG_DEP_KEY, &TSCONFIG_DEP_VALUE.to_owned());
    graph.add_node(FileNode {
        file_id: FileId::from_root_relative(
            &RootRelativePath::new("tsconfig.base.json".to_owned()),
            &mut interner,
        ),
        path: RootRelativePath::new("tsconfig.base.json".to_owned()),
        annotations: base,
    });
    for i in 0..COUNT {
        let dir = root.path().join(format!("pkg-{i:02}"));
        std::fs::create_dir_all(dir.join("src")).expect("create package dir");
        std::fs::write(
            dir.join("tsconfig.json"),
            r#"{ "extends": "../tsconfig.base.json", "compilerOptions": {} }"#,
        )
        .expect("write package tsconfig");
        let mut annotations = Annotations::new();
        annotations.set(&TSCONFIG_DEP_KEY, &TSCONFIG_DEP_VALUE.to_owned());
        annotations.set(&TSCONFIG_EXTENDS_KEY, &"../tsconfig.base.json".to_owned());
        let path = RootRelativePath::new(format!("pkg-{i:02}/tsconfig.json"));
        graph.add_node(FileNode {
            file_id: FileId::from_root_relative(&path, &mut interner),
            path,
            annotations,
        });
        add_node(
            &mut graph,
            &mut interner,
            &format!("pkg-{i:02}/src/index.ts"),
            None,
        );
    }
    let facts = FactsMap::new();
    let inputs = Inputs {
        root: root.path(),
        facts: &facts,
        vfs: &OsFs,
        file_set: None,
    };
    reduce_with(
        &TsconfigDepReducer::new(),
        &mut graph,
        &mut interner,
        &inputs,
    );
    edge_paths(&graph, &interner)
}

#[test]
fn the_tsconfig_dep_reducer_adds_edges_in_the_same_order_for_two_builds() {
    assert_same(tsconfig_edges(), tsconfig_edges());
}
