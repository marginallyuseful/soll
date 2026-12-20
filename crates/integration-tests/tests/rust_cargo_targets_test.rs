//! Cargo target roots in the Rust pipeline: module resolution from test
//! targets and nextest filters for directory and `[[test]]` targets.

use std::fs;
use std::path::{Path, PathBuf};

use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_core::{FileId, WorkspaceDiscovery};
use soll_discovery::CargoWorkspaceDiscovery;
use soll_graph::affected::AffectedSet;
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::builtins::rust_test_filter::NEXTEST_FILTER;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::SelectionTask;
use soll_plugin::registry::PluginRegistry;
use tempfile::TempDir;

const TEST_FN: &str = "#[test]\nfn it_works() {}\n";

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn fixture() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "crates/alpha/Cargo.toml",
        "[package]\nname = \"alpha-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[[test]]\nname = \"x\"\npath = \"it/x.rs\"\n",
    );
    write(root, "crates/alpha/src/lib.rs", "pub fn alpha() {}\n");
    write(
        root,
        "crates/alpha/tests/paths.rs",
        &format!("mod support;\n{TEST_FN}"),
    );
    write(
        root,
        "crates/alpha/tests/support/mod.rs",
        "pub fn helper() {}\n",
    );
    write(
        root,
        "crates/alpha/tests/suite/main.rs",
        &format!("mod shared;\n{TEST_FN}"),
    );
    write(
        root,
        "crates/alpha/tests/suite/shared.rs",
        "pub fn shared() {}\n",
    );
    write(root, "crates/alpha/it/x.rs", TEST_FN);
    dir
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn affected_filters(root: &Path, changed: &str) -> Vec<(String, String)> {
    let mut files = Vec::new();
    collect(&root.join("crates"), &mut files);
    let topology = CargoWorkspaceDiscovery.discover(root, &OsFs).unwrap();
    let registry = PluginRegistry::new().with_defaults();
    let input = PipelineInput {
        files: &files,
        root,
        topology: &topology,
        vfs: &OsFs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _) = FactsPipelineBuilder::new()
        .with_registry(registry.build_fact_registry())
        .with_pipeline(compose_pipeline(
            &SollConfig::default(),
            registry.build_reducers(),
        ))
        .build(&input, &mut ReducerCache::new());
    let changed_id = result
        .interner
        .lookup(changed)
        .map(FileId::new)
        .unwrap_or_else(|| panic!("{changed} not in the interner"));
    let affected = AffectedSet::compute(&[changed_id], &result.graph, SelectionTask::default());
    let mut out: Vec<(String, String)> = result
        .graph
        .nodes_by_path()
        .filter(|n| affected.is_affected(n.file_id))
        .filter_map(|n| {
            n.annotations
                .get(&NEXTEST_FILTER)
                .map(|f| (n.path.as_str().to_owned(), f))
        })
        .collect();
    out.sort();
    out
}

#[test]
fn rust_cargo_targets_directory_target_gets_binary_filter() {
    let dir = fixture();
    let got = affected_filters(dir.path(), "crates/alpha/tests/suite/main.rs");
    assert_eq!(
        got,
        vec![(
            "crates/alpha/tests/suite/main.rs".to_owned(),
            "package(alpha-pkg) & binary(suite)".to_owned()
        )]
    );
}

#[test]
fn rust_cargo_targets_change_of_support_module_selects_declaring_test_target() {
    let dir = fixture();
    let got = affected_filters(dir.path(), "crates/alpha/tests/support/mod.rs");
    assert_eq!(
        got,
        vec![(
            "crates/alpha/tests/paths.rs".to_owned(),
            "package(alpha-pkg) & binary(paths)".to_owned()
        )]
    );
}

#[test]
fn rust_cargo_targets_change_of_directory_target_module_selects_directory_target() {
    let dir = fixture();
    let got = affected_filters(dir.path(), "crates/alpha/tests/suite/shared.rs");
    assert_eq!(
        got,
        vec![(
            "crates/alpha/tests/suite/main.rs".to_owned(),
            "package(alpha-pkg) & binary(suite)".to_owned()
        )]
    );
}

#[test]
fn rust_cargo_targets_declared_test_path_gets_declared_name() {
    let dir = fixture();
    let got = affected_filters(dir.path(), "crates/alpha/it/x.rs");
    assert_eq!(
        got,
        vec![(
            "crates/alpha/it/x.rs".to_owned(),
            "package(alpha-pkg) & binary(x)".to_owned()
        )]
    );
}

#[test]
fn rust_cargo_targets_flat_test_file_gets_binary_filter() {
    let dir = fixture();
    let got = affected_filters(dir.path(), "crates/alpha/tests/paths.rs");
    assert_eq!(
        got,
        vec![(
            "crates/alpha/tests/paths.rs".to_owned(),
            "package(alpha-pkg) & binary(paths)".to_owned()
        )]
    );
}
