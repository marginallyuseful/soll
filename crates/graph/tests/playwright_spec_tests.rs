use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::config::SollConfig;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::playwright_config::{
    PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE, PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
};
use soll_facts::types::FactsMap;
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::reducer::builtins::playwright_config::PlaywrightConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{FileNode, ImportGraph};

fn add(
    graph: &mut ImportGraph,
    interner: &mut Interner,
    path: &str,
    mark: Option<(bool, &str)>,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    match mark {
        Some((true, value)) => annotations.set(&PLAYWRIGHT_CONFIG_KEY, &value.to_owned()),
        Some((false, value)) => annotations.set(&PLAYWRIGHT_SETUP_KEY, &value.to_owned()),
        None => {}
    }
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

fn run(graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let mut ctx = ReducerContext {
        graph,
        facts: &facts,
        interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    PlaywrightConfigReducer::new().reduce(&mut ctx);
}

#[test]
fn default_pipeline_runs_the_playwright_config_reducer() {
    let debug = format!(
        "{:?}",
        compose_pipeline(&SollConfig::default(), PluginReducers::empty())
    );
    assert!(debug.contains("PlaywrightConfig"), "{debug}");
}

#[test]
fn spec_that_imports_playwright_test_is_linked_to_its_config_and_setup() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "e2e/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let setup = add(
        &mut graph,
        &mut interner,
        "e2e/global-setup.ts",
        Some((false, PLAYWRIGHT_SETUP_VALUE)),
    );
    let spec = add(&mut graph, &mut interner, "e2e/tests/login.spec.ts", None);
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    let targets: Vec<FileId> = graph.imports(spec).map(|e| e.to).collect();
    assert!(targets.contains(&config));
    assert!(targets.contains(&setup));
}

#[test]
fn spec_outside_the_config_directory_is_not_linked_to_that_config() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "e2e/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let other_config = add(
        &mut graph,
        &mut interner,
        "apps/web/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let spec = add(
        &mut graph,
        &mut interner,
        "apps/web/tests/home.spec.ts",
        None,
    );
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    let targets: Vec<FileId> = graph.imports(spec).map(|e| e.to).collect();
    assert!(targets.contains(&other_config));
    assert!(!targets.contains(&config));
}

#[test]
fn config_in_a_subdirectory_is_linked_from_specs_next_to_that_directory() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "config/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let setup = add(
        &mut graph,
        &mut interner,
        "config/global-setup.ts",
        Some((false, PLAYWRIGHT_SETUP_VALUE)),
    );
    let other_config = add(
        &mut graph,
        &mut interner,
        "apps/web/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let spec = add(&mut graph, &mut interner, "e2e/login.spec.ts", None);
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    let targets: Vec<FileId> = graph.imports(spec).map(|e| e.to).collect();
    assert!(targets.contains(&config));
    assert!(targets.contains(&setup));
    assert!(!targets.contains(&other_config));
}

#[test]
fn config_with_specs_of_its_own_does_not_take_specs_of_other_directories() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "website/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let own = add(&mut graph, &mut interner, "website/e2e/w.spec.ts", None);
    let other = add(
        &mut graph,
        &mut interner,
        "packages/p1/tests/c.spec.ts",
        None,
    );
    graph.add_file_to_external_edge(own, "@playwright/test");
    graph.add_file_to_external_edge(other, "@playwright/test");
    run(&mut graph, &mut interner);
    assert!(graph.imports(own).any(|e| e.to == config));
    assert!(!graph.imports(other).any(|e| e.to == config));
}

#[test]
fn config_without_specs_below_it_still_takes_specs_next_to_its_directory() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "config/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let spec = add(&mut graph, &mut interner, "e2e/a.spec.ts", None);
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    assert!(graph.imports(spec).any(|e| e.to == config));
}

fn fixture_and_setup_files_next_to_a_config(extra: &str) {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "config/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let helper = add(&mut graph, &mut interner, extra, None);
    let spec = add(&mut graph, &mut interner, "e2e/a.spec.ts", None);
    graph.add_file_to_external_edge(helper, "@playwright/test");
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    assert!(graph.imports(spec).any(|e| e.to == config));
}

#[test]
fn fixture_file_next_to_the_config_does_not_hide_the_fallback() {
    fixture_and_setup_files_next_to_a_config("config/fixtures.ts");
}

#[test]
fn auth_setup_file_next_to_the_config_does_not_hide_the_fallback() {
    fixture_and_setup_files_next_to_a_config("config/auth.setup.ts");
}

#[test]
fn spec_file_below_the_config_still_hides_the_fallback() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let config = add(
        &mut graph,
        &mut interner,
        "config/playwright.config.ts",
        Some((true, PLAYWRIGHT_CONFIG_VALUE)),
    );
    let own = add(&mut graph, &mut interner, "config/own.spec.ts", None);
    let spec = add(&mut graph, &mut interner, "e2e/a.spec.ts", None);
    graph.add_file_to_external_edge(own, "@playwright/test");
    graph.add_file_to_external_edge(spec, "@playwright/test");
    run(&mut graph, &mut interner);
    assert!(graph.imports(own).any(|e| e.to == config));
    assert!(!graph.imports(spec).any(|e| e.to == config));
}
