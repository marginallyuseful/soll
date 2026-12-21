//! The Python reducer on repositories with one test file in each of many directories without `__init__.py`.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::config::SollConfig;
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, PipelineInput,
};
use soll_graph::reducer::cache::ReducerCache;
use soll_plugin::registry::PluginRegistry;

const ROOT: &str = "/project";
const PYTHON_REDUCER: &str = "Python";
const LARGE_MODULE_COUNT: usize = 3000;
const SMALL_MODULE_COUNT: usize = 40;
const LARGE_REPOSITORY_BUDGET_MS: u64 = 20000;

fn module_path(index: usize) -> String {
    format!("src/mod_{index}.py")
}

fn test_path(index: usize) -> String {
    format!("tests/t_{index}/test_mod_{index}.py")
}

fn test_source(index: usize) -> String {
    format!("from src import mod_{index}\n\n\ndef test_value():\n    assert mod_{index}.VALUE\n")
}

fn repository_without_test_packages(module_count: usize) -> Vec<(String, String)> {
    let mut files = vec![
        (
            "pytest.ini".to_string(),
            "[pytest]\ntestpaths = tests\n".to_string(),
        ),
        ("src/__init__.py".to_string(), String::new()),
    ];
    for index in 0..module_count {
        files.push((module_path(index), format!("VALUE = {index}\n")));
        files.push((test_path(index), test_source(index)));
    }
    files
}

fn build(files: &[(String, String)]) -> (GraphBuildResult, BuildTiming) {
    let mut fs = MemoryFs::new();
    for (path, content) in files {
        fs.add_file(&format!("{ROOT}/{path}"), content);
    }
    let tracked: FxHashSet<String> = files.iter().map(|(path, _)| path.clone()).collect();
    let python_files: Vec<PathBuf> = files
        .iter()
        .filter(|(path, _)| path.ends_with(".py"))
        .map(|(path, _)| PathBuf::from(format!("{ROOT}/{path}")))
        .collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &python_files,
        root: Path::new(ROOT),
        topology: &topology,
        vfs: &fs,
        file_set: Some(&tracked),
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let reducers = PluginRegistry::new().with_defaults().build_reducers();
    FactsPipelineBuilder::new()
        .with_pipeline(compose_pipeline(&SollConfig::default(), reducers))
        .build(&input, &mut ReducerCache::new())
}

fn python_reducer_ms(timing: &BuildTiming) -> u64 {
    timing
        .pipeline
        .graph_reducers
        .iter()
        .find(|(name, _)| name == PYTHON_REDUCER)
        .map(|(_, milliseconds)| *milliseconds)
        .expect("the Python reducer ran")
}

fn module_targets_of(result: &GraphBuildResult, importer: &str) -> Vec<String> {
    let importer = result
        .interner
        .lookup(importer)
        .map(FileId::new)
        .expect("the importer is in the graph");
    let mut targets: Vec<String> = result
        .graph
        .imports(importer)
        .map(|edge| edge.to.resolve(&result.interner).to_string())
        .filter(|target| target.starts_with("src/mod_"))
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

#[test]
fn python_reducer_time_stays_low_with_many_test_directories_without_init_files() {
    let files = repository_without_test_packages(LARGE_MODULE_COUNT);

    let (_result, timing) = build(&files);

    let milliseconds = python_reducer_ms(&timing);
    assert!(
        milliseconds < LARGE_REPOSITORY_BUDGET_MS,
        "the Python reducer took {milliseconds} ms for {LARGE_MODULE_COUNT} test directories, the budget is {LARGE_REPOSITORY_BUDGET_MS} ms"
    );
}

#[test]
fn each_test_file_reaches_only_its_own_module_when_test_directories_have_no_init_files() {
    let files = repository_without_test_packages(SMALL_MODULE_COUNT);

    let (result, _timing) = build(&files);

    for index in 0..SMALL_MODULE_COUNT {
        assert_eq!(
            module_targets_of(&result, &test_path(index)),
            vec![module_path(index)],
            "test file {index}"
        );
    }
}
