use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::reducer::builtins::vitest_config::VitestConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{FileNode, ImportGraph};
use soll_parser::types::ParsedFile;
use soll_vitest_config::types::{ConfigFileRef, ConfigOption, VitestConfig};

const FILES: &[&str] = &[
    "packages/a/package.json",
    "packages/a/config/vitest.config.ts",
    "packages/a/test/setup.ts",
    "packages/a/test/global.ts",
    "packages/a/src/x.test.ts",
    "packages/b/package.json",
    "packages/b/vitest.config.ts",
    "packages/b/src/y.test.ts",
];

fn fact(path: &str, interner: &mut Interner, config: Option<&VitestConfig>) -> FileFact {
    let rpath = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    if let Some(config) = config {
        annotations.set(&soll_facts::custom::vitest_config::VITEST_CONFIG, config);
    }
    FileFact {
        file_id,
        path: rpath,
        category: soll_core::category::FileCategory::Source(
            soll_core::category::Language::TypeScript,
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

fn config(file_refs: Vec<ConfigFileRef>) -> VitestConfig {
    VitestConfig {
        file_refs,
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
    }
}

fn build() -> (ImportGraph, Interner) {
    let config_a = config(vec![
        ConfigFileRef {
            option: ConfigOption::SetupFiles,
            specifier: "./test/setup.ts".to_owned(),
        },
        ConfigFileRef {
            option: ConfigOption::GlobalSetup,
            specifier: "./test/global.ts".to_owned(),
        },
    ]);
    let config_b = config(vec![]);
    build_with(
        FILES,
        &[
            ("packages/a/config/vitest.config.ts", config_a),
            ("packages/b/vitest.config.ts", config_b),
        ],
    )
}

fn build_with(files: &[&str], configs: &[(&str, VitestConfig)]) -> (ImportGraph, Interner) {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();
    for path in files {
        let config = configs
            .iter()
            .find(|(config_path, _)| config_path == path)
            .map(|(_, config)| config);
        let f = fact(path, &mut interner, config);
        graph.add_node(FileNode {
            file_id: f.file_id,
            path: f.path.clone(),
            annotations: Annotations::new(),
        });
        facts.insert(f);
    }
    let file_set: FxHashSet<String> = files.iter().map(|p| (*p).to_owned()).collect();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new("/p"),
        diagnostics: &mut diag,
        topology: &topology,
        file_set: Some(&file_set),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    VitestConfigReducer::new().reduce(&mut ctx);
    (graph, interner)
}

fn has_edge(graph: &ImportGraph, interner: &mut Interner, from: &str, to: &str) -> bool {
    let from = FileId::from_root_relative(&RootRelativePath::new(from.to_owned()), interner);
    let to = FileId::from_root_relative(&RootRelativePath::new(to.to_owned()), interner);
    graph.imports(from).any(|e| e.to == to)
}

#[test]
fn config_in_a_subdirectory_links_setup_files_of_the_package_root() {
    let (graph, mut interner) = build();
    let config = "packages/a/config/vitest.config.ts";
    assert!(has_edge(
        &graph,
        &mut interner,
        config,
        "packages/a/test/setup.ts"
    ));
    assert!(has_edge(
        &graph,
        &mut interner,
        config,
        "packages/a/test/global.ts"
    ));
}

#[test]
fn config_in_a_subdirectory_keeps_the_edge_relative_to_the_config() {
    let (graph, mut interner) = build();
    let config = "packages/a/config/vitest.config.ts";
    assert!(has_edge(
        &graph,
        &mut interner,
        config,
        "packages/a/config/test/setup.ts"
    ));
}

#[test]
fn config_in_a_subdirectory_is_linked_from_the_tests_of_its_package() {
    let (graph, mut interner) = build();
    let config = "packages/a/config/vitest.config.ts";
    assert!(has_edge(
        &graph,
        &mut interner,
        "packages/a/src/x.test.ts",
        config
    ));
    assert!(!has_edge(
        &graph,
        &mut interner,
        "packages/b/src/y.test.ts",
        config
    ));
}

const NESTED_FILES: &[&str] = &[
    "vitest.config.ts",
    "setup.ts",
    "packages/a/package.json",
    "packages/a/e2e/vitest.config.ts",
    "packages/a/src/x.test.ts",
    "packages/a/e2e/y.e2e.ts",
];

fn build_nested() -> (ImportGraph, Interner) {
    let root = config(vec![ConfigFileRef {
        option: ConfigOption::SetupFiles,
        specifier: "./setup.ts".to_owned(),
    }]);
    let mut e2e = config(vec![]);
    e2e.include = vec!["**/*.e2e.ts".to_owned()];
    build_with(
        NESTED_FILES,
        &[
            ("vitest.config.ts", root),
            ("packages/a/e2e/vitest.config.ts", e2e),
        ],
    )
}

#[test]
fn root_config_stays_linked_from_tests_of_a_package_with_a_config_in_a_subdirectory() {
    let (graph, mut interner) = build_nested();
    assert!(has_edge(
        &graph,
        &mut interner,
        "packages/a/src/x.test.ts",
        "vitest.config.ts"
    ));
}

#[test]
fn config_in_a_subdirectory_still_links_its_own_tests_next_to_the_root_config() {
    let (graph, mut interner) = build_nested();
    assert!(has_edge(
        &graph,
        &mut interner,
        "packages/a/e2e/y.e2e.ts",
        "packages/a/e2e/vitest.config.ts"
    ));
    assert!(!has_edge(
        &graph,
        &mut interner,
        "packages/a/src/x.test.ts",
        "packages/a/e2e/vitest.config.ts"
    ));
}
