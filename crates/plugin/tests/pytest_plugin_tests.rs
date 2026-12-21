//! Edges and marks of the pytest plugin, and the `soll affected pytest` projection.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use serde_json::{json, Value};
use soll_core::config::SollConfig;
use soll_core::{FileId, MemoryFs, WorkspaceTopology};
use soll_facts::types::FactsMap;
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::compose::compose_pipeline;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::EdgeKind;
use soll_plugin::builtins::pytest::{PYTEST_CONFIG_PARSED, PYTEST_TEST};
use soll_plugin::registry::PluginRegistry;
use soll_plugin::traits::ProjectionContext;

const ROOT: &str = "/project";
const EMPTY: &str = "";
const MODULE: &str = "VALUE = 1\n";
const PASSING_TEST: &str = "def test_passes():\n    assert True\n";
const EMPTY_PYTEST_INI: &str = "[pytest]\n";

const API_CONFIG: &str = "services/api/pytest.ini";
const API_TEST: &str = "services/api/tests/test_orders.py";
const WEB_CONFIG: &str = "services/web/pyproject.toml";
const NESTED_CONFIGS: [(&str, &str); 5] = [
    ("pytest.ini", EMPTY_PYTEST_INI),
    ("conftest.py", EMPTY),
    ("tests/test_root.py", PASSING_TEST),
    ("sub/pytest.ini", EMPTY_PYTEST_INI),
    ("sub/tests/test_x.py", PASSING_TEST),
];
const TESTPATHS_OUTSIDE_THE_ROOTDIR: [(&str, &str); 3] = [
    (
        "services/api/pytest.ini",
        "[pytest]\ntestpaths = ../lib/tests\n",
    ),
    ("services/api/tests/test_api.py", PASSING_TEST),
    ("services/lib/tests/test_lib.py", PASSING_TEST),
];
const TWO_PROJECTS: [(&str, &str); 5] = [
    (API_CONFIG, EMPTY_PYTEST_INI),
    (API_TEST, PASSING_TEST),
    ("services/api/tests/unit/test_tax.py", PASSING_TEST),
    (WEB_CONFIG, "[tool.pytest.ini_options]\n"),
    ("services/web/tests/test_pages.py", PASSING_TEST),
];

fn build(files: &[(&str, &str)]) -> GraphBuildResult {
    let mut fs = MemoryFs::new();
    for (path, content) in files {
        fs.add_file(&format!("{ROOT}/{path}"), content);
    }
    let tracked: FxHashSet<String> = files.iter().map(|(path, _)| path.to_string()).collect();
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
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_pipeline(compose_pipeline(&SollConfig::default(), reducers))
        .build(&input, &mut ReducerCache::new());
    result
}

fn file_id(result: &GraphBuildResult, path: &str) -> FileId {
    result
        .interner
        .lookup(path)
        .map(FileId::new)
        .unwrap_or_else(|| panic!("{path} is not in the graph"))
}

fn targets_of(result: &GraphBuildResult, importer: &str) -> Vec<String> {
    let mut targets: Vec<String> = result
        .graph
        .imports(file_id(result, importer))
        .map(|edge| edge.to.resolve(&result.interner).to_string())
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

#[allow(clippy::disallowed_methods)]
fn test_mark(result: &GraphBuildResult, path: &str) -> Option<Vec<String>> {
    result
        .graph
        .nodes()
        .find(|node| node.path.as_str() == path)
        .and_then(|node| node.annotations.get(&PYTEST_TEST))
}

#[allow(clippy::disallowed_methods)]
fn config_mark(result: &GraphBuildResult, path: &str) -> Option<bool> {
    result
        .graph
        .nodes()
        .find(|node| node.path.as_str() == path)
        .and_then(|node| node.annotations.get(&PYTEST_CONFIG_PARSED))
}

fn reports(result: &GraphBuildResult) -> Vec<(String, String)> {
    result
        .diagnostics
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            (
                diagnostic.file.clone().unwrap_or_default(),
                diagnostic.message.clone(),
            )
        })
        .collect()
}

fn affected_tests(result: &GraphBuildResult, changed: &str) -> Vec<String> {
    let affected = AffectedSet::compute(
        &[file_id(result, changed)],
        &result.graph,
        SelectionTask::Typecheck,
    );
    #[allow(clippy::disallowed_methods)]
    let mut tests: Vec<String> = result
        .graph
        .nodes()
        .filter(|node| affected.is_affected(node.file_id))
        .filter(|node| node.annotations.has(&PYTEST_TEST))
        .map(|node| node.path.as_str().to_string())
        .collect();
    tests.sort_unstable();
    tests
}

fn projection(result: &GraphBuildResult, changed: &[&str]) -> Value {
    let changed_ids: Vec<FileId> = changed
        .iter()
        .filter_map(|path| result.interner.lookup(path))
        .map(FileId::new)
        .filter(|id| result.graph.node(*id).is_some())
        .collect();
    let changed_paths: Vec<String> = changed.iter().map(|path| path.to_string()).collect();
    let affected = AffectedSet::compute(&changed_ids, &result.graph, SelectionTask::Typecheck);
    let facts = FactsMap::new();
    let ctx = ProjectionContext {
        graph: &result.graph,
        affected: Some(&affected),
        facts: &facts,
        interner: &result.interner,
        inspected_file: None,
        root: Path::new(ROOT),
        changed_paths: &changed_paths,
    };
    let registry = PluginRegistry::new().with_defaults();
    let data = registry
        .get("pytest")
        .expect("the pytest plugin is a default plugin")
        .affected_projection(&ctx)
        .expect("the pytest projection succeeds")
        .expect("the pytest plugin has an affected projection");
    serde_json::to_value(&*data).expect("the projection is JSON")
}

fn rootdirs(data: &Value) -> Vec<&str> {
    data["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .filter_map(|project| project["rootdir"].as_str())
        .collect()
}

fn project<'v>(data: &'v Value, rootdir: &str) -> &'v Value {
    data["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .find(|project| project["rootdir"] == rootdir)
        .unwrap_or_else(|| panic!("no project {rootdir:?} in {data}"))
}

#[test]
fn test_edges_to_each_conftest_up_to_root() {
    let result = build(&[
        ("conftest.py", EMPTY),
        ("tests/conftest.py", EMPTY),
        ("tests/unit/conftest.py", EMPTY),
        ("tests/unit/test_a.py", PASSING_TEST),
    ]);

    assert_eq!(
        targets_of(&result, "tests/unit/test_a.py"),
        ["conftest.py", "tests/conftest.py", "tests/unit/conftest.py"]
    );
}

#[test]
fn test_edges_to_the_conftest_of_another_directory_of_its_session() {
    let result = build(&[
        ("tests/api/conftest.py", EMPTY),
        ("tests/api/test_api.py", PASSING_TEST),
        ("tests/web/test_web.py", PASSING_TEST),
    ]);

    assert_eq!(
        targets_of(&result, "tests/web/test_web.py"),
        ["tests/api/conftest.py"]
    );
}

#[test]
fn test_and_conftest_edge_to_the_init_file_of_each_package_that_contains_them() {
    let result = build(&[
        ("tests/__init__.py", EMPTY),
        ("tests/unit/__init__.py", EMPTY),
        ("tests/unit/conftest.py", EMPTY),
        ("tests/unit/test_a.py", PASSING_TEST),
        ("other/test_b.py", PASSING_TEST),
    ]);

    assert_eq!(
        targets_of(&result, "tests/unit/test_a.py"),
        [
            "tests/__init__.py",
            "tests/unit/__init__.py",
            "tests/unit/conftest.py"
        ]
    );
    assert_eq!(
        targets_of(&result, "tests/unit/conftest.py"),
        ["tests/__init__.py", "tests/unit/__init__.py"]
    );
    assert_eq!(
        targets_of(&result, "other/test_b.py"),
        ["tests/unit/conftest.py"]
    );
}

#[test]
fn test_edges_to_config_files_and_p_plugins() {
    let result = build(&[
        ("pytest.ini", "[pytest]\naddopts = -p plugins.shared\n"),
        (
            "pyproject.toml",
            "[project.entry-points.pytest11]\nrecorder = \"recorder.plugin\"\n",
        ),
        ("plugins/__init__.py", EMPTY),
        ("plugins/shared.py", MODULE),
        ("recorder/__init__.py", EMPTY),
        ("recorder/plugin.py", MODULE),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_a.py"),
        [
            "plugins/__init__.py",
            "plugins/shared.py",
            "pyproject.toml",
            "pytest.ini",
            "recorder/__init__.py",
            "recorder/plugin.py",
        ]
    );
    assert!(reports(&result).is_empty(), "{:?}", reports(&result));
}

#[test]
fn plugin_module_that_the_repository_lacks_is_reported() {
    let result = build(&[
        (
            "pytest.ini",
            "[pytest]\naddopts = -p plugins.missing -p xdist\n",
        ),
        ("plugins/__init__.py", EMPTY),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    assert_eq!(
        reports(&result),
        [(
            "pytest.ini".to_string(),
            "cannot resolve the pytest plugin 'plugins.missing' from 'pytest.ini': \
             the repository has no module `plugins.missing`"
                .to_string()
        )]
    );
    assert_eq!(
        targets_of(&result, "tests/test_a.py"),
        ["plugins/__init__.py", "pytest.ini"]
    );
}

#[test]
fn pytest_plugins_in_one_module_reaches_all_session_tests() {
    let result = build(&[
        ("conftest.py", "pytest_plugins = [\"fixtures.database\"]\n"),
        ("fixtures/__init__.py", EMPTY),
        ("fixtures/database.py", MODULE),
        ("tests/test_a.py", PASSING_TEST),
        ("tests/unit/test_b.py", PASSING_TEST),
    ]);

    assert_eq!(
        affected_tests(&result, "fixtures/database.py"),
        ["tests/test_a.py", "tests/unit/test_b.py"]
    );
}

#[test]
fn pytest_plugins_in_a_test_module_reaches_each_other_test() {
    let result = build(&[
        ("fixtures/__init__.py", EMPTY),
        ("fixtures/database.py", MODULE),
        (
            "tests/test_a.py",
            "pytest_plugins = [\"fixtures.database\"]\n\n\ndef test_a():\n    assert True\n",
        ),
        ("tests/unit/test_b.py", PASSING_TEST),
    ]);

    assert_eq!(
        targets_of(&result, "tests/unit/test_b.py"),
        ["tests/test_a.py"]
    );
    assert_eq!(
        affected_tests(&result, "fixtures/database.py"),
        ["tests/test_a.py", "tests/unit/test_b.py"]
    );
}

fn edge_kinds_between(result: &GraphBuildResult, from: &str, to: &str) -> Vec<(EdgeKind, bool)> {
    let to = file_id(result, to);
    let mut kinds: Vec<(EdgeKind, bool)> = result
        .graph
        .imports(file_id(result, from))
        .filter(|edge| edge.to == to)
        .map(|edge| (edge.kind, edge.raw_specifier.is_some()))
        .collect();
    kinds.sort_by_key(|(kind, has_specifier)| (format!("{kind:?}"), *has_specifier));
    kinds
}

const DECLARING_TEST: &str =
    "pytest_plugins = [\"fixtures.database\"]\n\n\ndef test_a():\n    assert True\n";

#[test]
fn declaration_edge_has_its_own_kind_and_no_specifier() {
    let result = build(&[
        ("fixtures/__init__.py", EMPTY),
        ("fixtures/database.py", MODULE),
        ("tests/test_a.py", DECLARING_TEST),
        ("tests/unit/test_b.py", PASSING_TEST),
    ]);

    assert_eq!(
        edge_kinds_between(&result, "tests/unit/test_b.py", "tests/test_a.py"),
        [(EdgeKind::PluginDeclaration, false)]
    );
}

#[test]
fn import_statement_of_the_declaring_file_keeps_its_own_edge_kind() {
    let result = build(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("fixtures/__init__.py", EMPTY),
        ("fixtures/database.py", MODULE),
        ("tests/__init__.py", EMPTY),
        ("tests/test_a.py", DECLARING_TEST),
        (
            "tests/test_b.py",
            "from tests import test_a\n\n\ndef test_b():\n    assert test_a\n",
        ),
    ]);

    let kinds = edge_kinds_between(&result, "tests/test_b.py", "tests/test_a.py");

    assert!(kinds.contains(&(EdgeKind::Resolved, true)), "{kinds:?}");
}

#[test]
fn doctest_txt_is_test_node() {
    let result = build(&[
        ("conftest.py", EMPTY),
        ("docs/test_usage.txt", ">>> 1 + 1\n2\n"),
        ("docs/notes.txt", "Notes.\n"),
        ("pkg/mod.py", MODULE),
    ]);

    assert_eq!(
        test_mark(&result, "docs/test_usage.txt"),
        Some(vec![String::new()])
    );
    assert_eq!(targets_of(&result, "docs/test_usage.txt"), ["conftest.py"]);
    assert_eq!(test_mark(&result, "docs/notes.txt"), None);
    assert_eq!(test_mark(&result, "pkg/mod.py"), None);
}

#[test]
fn test_imports_a_module_next_to_it_without_an_init_file() {
    let result = build(&[
        ("tests/helpers.py", MODULE),
        ("tests/test_x.py", "import helpers\n"),
    ]);

    assert_eq!(targets_of(&result, "tests/test_x.py"), ["tests/helpers.py"]);
}

#[test]
fn test_mark_has_the_rootdir_of_each_run_that_collects_the_test() {
    let result = build(&TWO_PROJECTS);

    assert_eq!(
        test_mark(&result, API_TEST),
        Some(vec![String::new(), "services/api".to_string()])
    );
    assert_eq!(config_mark(&result, API_CONFIG), Some(true));
    assert_eq!(config_mark(&result, WEB_CONFIG), Some(true));
    assert_eq!(targets_of(&result, API_TEST), [API_CONFIG]);
}

#[test]
fn test_mark_has_the_rootdir_of_each_config_above_the_test() {
    let result = build(&NESTED_CONFIGS);

    assert_eq!(
        test_mark(&result, "sub/tests/test_x.py"),
        Some(vec![String::new(), "sub".to_string()])
    );
    assert_eq!(
        test_mark(&result, "tests/test_root.py"),
        Some(vec![String::new()])
    );
}

#[test]
fn test_mark_has_no_rootdir_of_a_config_above_whose_run_does_not_collect_the_test() {
    let result = build(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
        ("tests/test_root.py", PASSING_TEST),
        ("sub/pytest.ini", EMPTY_PYTEST_INI),
        ("sub/tests/test_x.py", PASSING_TEST),
    ]);

    assert_eq!(
        test_mark(&result, "sub/tests/test_x.py"),
        Some(vec!["sub".to_string()])
    );
    assert_eq!(
        test_mark(&result, "tests/test_root.py"),
        Some(vec![String::new()])
    );
}

#[test]
fn test_mark_has_no_root_rootdir_for_a_file_that_only_a_nested_config_collects() {
    let result = build(&[
        ("sub/pytest.ini", "[pytest]\npython_files = check_*.py\n"),
        ("sub/check_x.py", PASSING_TEST),
    ]);

    assert_eq!(
        test_mark(&result, "sub/check_x.py"),
        Some(vec!["sub".to_string()])
    );
}

#[test]
fn test_mark_has_the_rootdir_of_a_config_whose_testpaths_reach_the_test_from_outside() {
    let result = build(&TESTPATHS_OUTSIDE_THE_ROOTDIR);

    assert_eq!(
        test_mark(&result, "services/lib/tests/test_lib.py"),
        Some(vec![String::new(), "services/api".to_string()])
    );
}

#[test]
fn test_mark_has_no_rootdir_of_an_unparsed_config() {
    let result = build(&[
        ("pytest.ini", "addopts = -q\n"),
        ("sub/pytest.ini", EMPTY_PYTEST_INI),
        ("sub/tests/test_x.py", PASSING_TEST),
    ]);

    assert_eq!(config_mark(&result, "pytest.ini"), Some(false));
    assert_eq!(
        test_mark(&result, "sub/tests/test_x.py"),
        Some(vec!["sub".to_string()])
    );
}

#[test]
fn test_below_an_unparsed_config_keeps_the_rootdir_of_a_parsed_config_above_it() {
    let result = build(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("sub/pytest.ini", "addopts = -q\n"),
        ("sub/tests/test_x.py", PASSING_TEST),
        ("sub/app.py", MODULE),
    ]);

    assert_eq!(config_mark(&result, "sub/pytest.ini"), Some(false));
    assert_eq!(
        test_mark(&result, "sub/tests/test_x.py"),
        Some(vec![String::new()])
    );
    assert_eq!(test_mark(&result, "sub/app.py"), None);
}

#[test]
fn config_problem_is_reported() {
    let result = build(&[
        ("pytest.ini", "[pytest]\naddopts = --frobnicate\n"),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    assert_eq!(
        reports(&result),
        [(
            "pytest.ini".to_string(),
            "pytest configuration: addopts: soll does not know the option --frobnicate, \
             a plugin can make it collect more files"
                .to_string()
        )]
    );
}

#[test]
fn file_below_an_unparsed_config_has_no_test_mark() {
    let result = build(&[
        ("pytest.ini", "addopts = -q\n"),
        ("tests/test_a.py", PASSING_TEST),
        ("pkg/mod.py", MODULE),
    ]);

    assert_eq!(config_mark(&result, "pytest.ini"), Some(false));
    assert_eq!(test_mark(&result, "tests/test_a.py"), None);
    assert_eq!(test_mark(&result, "pkg/mod.py"), None);
}

#[test]
#[allow(clippy::disallowed_methods)]
fn repository_without_python_files_has_no_test_mark() {
    let result = build(&[("docs/test_notes.txt", "Notes.\n"), ("src/app.ts", EMPTY)]);

    assert!(result
        .graph
        .nodes()
        .all(|node| !node.annotations.has(&PYTEST_TEST)));
}

#[test]
fn projection_has_one_entry_per_project_with_paths_relative_to_the_rootdir() {
    let result = build(&TWO_PROJECTS);

    assert_eq!(
        projection(&result, &[API_CONFIG]),
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["services/api/tests/test_orders.py","services/api/tests/unit/test_tax.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir",".","--deselect","services/web/tests/test_pages.py::"],
                    "reasons": [],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": true,
                    "testFiles": ["tests/test_orders.py","tests/unit/test_tax.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [{"kind": "manifestChanged", "path": API_CONFIG}],
                },
                {
                    "rootdir": "services/web",
                    "config": "services/web/pyproject.toml",
                    "cwd": "services/web",
                    "runAll": false,
                    "testFiles": [],
                    "args": ["-c","pyproject.toml","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn projection_lists_a_test_in_the_entry_of_each_config_above_it() {
    let result = build(&NESTED_CONFIGS);

    assert_eq!(
        projection(&result, &["conftest.py"]),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["sub/tests/test_x.py","tests/test_root.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "sub",
                    "config": "sub/pytest.ini",
                    "cwd": "sub",
                    "runAll": false,
                    "testFiles": ["tests/test_x.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn projection_lists_a_test_outside_the_rootdir_with_a_path_relative_to_it() {
    let result = build(&TESTPATHS_OUTSIDE_THE_ROOTDIR);

    assert_eq!(
        projection(
            &result,
            &[
                "services/lib/tests/test_lib.py",
                "services/api/tests/test_api.py"
            ]
        ),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["services/api/tests/test_api.py","services/lib/tests/test_lib.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": false,
                    "testFiles": ["tests/test_api.py","../lib/tests/test_lib.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn projection_without_a_config_names_an_empty_config() {
    let result = build(&[("tests/test_a.py", PASSING_TEST)]);

    assert_eq!(
        projection(&result, &["tests/test_a.py"]),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["tests/test_a.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn projection_runs_all_tests_of_each_project_for_each_changed_path_without_a_node() {
    let result = build(&TWO_PROJECTS);

    for deleted in [
        "services/api/app/gone.py",
        "services/api/app/gone.so",
        "services/api/tests/data/gone.json",
        "services/api/tox.ini",
        "libs/gone.py",
    ] {
        let data = projection(&result, &[deleted]);

        let reasons = json!([{"kind": "deletedFile", "path": deleted}]);
        assert_eq!(data["runAll"], true, "{deleted}");
        assert_eq!(
            rootdirs(&data),
            [".", "services/api", "services/web"],
            "{deleted}"
        );
        for rootdir in [".", "services/api", "services/web"] {
            assert_eq!(project(&data, rootdir)["runAll"], true, "{deleted}");
            assert_eq!(project(&data, rootdir)["reasons"], reasons, "{deleted}");
        }
    }
}

#[test]
fn projection_lists_each_changed_path_without_a_node_in_each_project() {
    let result = build(&TWO_PROJECTS);

    let data = projection(
        &result,
        &["services/web/gone.md", "services/api/app/gone.py", API_TEST],
    );

    let reasons = json!([
        {"kind": "deletedFile", "path": "services/api/app/gone.py"},
        {"kind": "deletedFile", "path": "services/web/gone.md"},
    ]);
    assert_eq!(
        data,
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": true,
                    "testFiles": ["services/api/tests/test_orders.py"],
                    "args": ["-c", "/dev/null", "--rootdir", ".", "--confcutdir", "."],
                    "reasons": reasons,
                },
                {
                    "rootdir": "services/api",
                    "config": API_CONFIG,
                    "cwd": "services/api",
                    "runAll": true,
                    "testFiles": ["tests/test_orders.py"],
                    "args": ["-c", "pytest.ini", "--rootdir", "."],
                    "reasons": reasons,
                },
                {
                    "rootdir": "services/web",
                    "config": WEB_CONFIG,
                    "cwd": "services/web",
                    "runAll": true,
                    "testFiles": [],
                    "args": ["-c", "pyproject.toml", "--rootdir", "."],
                    "reasons": reasons,
                },
            ],
        })
    );
}

#[test]
fn projection_has_no_entry_for_a_deleted_file_in_a_repository_without_a_project() {
    let result = build(&[("src/app.py", MODULE)]);

    assert_eq!(
        projection(&result, &["src/gone.py"]),
        json!({"runAll": false, "projects": []})
    );
}

#[test]
fn projection_runs_all_tests_of_a_project_with_an_unparsed_config() {
    let result = build(&[
        ("pytest.ini", "addopts = -q\n"),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    assert_eq!(
        projection(&result, &[]),
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": true,
                    "testFiles": [],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [{"kind": "unparsedConfig", "path": "pytest.ini"}],
                },
            ],
        })
    );
}

#[test]
fn projection_runs_all_tests_of_a_project_whose_addopts_enable_pytest_mypy() {
    let result = build(&[
        ("pytest.ini", "[pytest]\naddopts = --mypy\n"),
        ("tests/test_a.py", PASSING_TEST),
        ("tests/test_b.py", PASSING_TEST),
    ]);

    assert_eq!(
        projection(&result, &["tests/test_a.py"]),
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": true,
                    "testFiles": ["tests/test_a.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [{"kind": "checkerPlugin", "option": "--mypy"}],
                },
            ],
        })
    );
}
