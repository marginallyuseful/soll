//! File-level edges that the Python reducer adds to the import graph.

use std::path::{Path, PathBuf};

use rustc_hash::FxHashSet;
use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::config::SollConfig;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs, Vfs, WorkspaceTopology};
use soll_facts::types::{ContentHash, FactsMap, FileFact};
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::builtins::python::{
    PythonReducer, SysPathLookup, DIRECTORY_EDGE_LIMIT, PYTHON_DIRECTORY_DEPENDENCIES,
};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, ImportGraph};
use soll_parser::python::{PythonTestLiteral, PYTHON_TEST_LITERALS};
use soll_parser::types::ParsedFile;
use soll_resolver::python_index::PythonRootSet;

const ROOT: &str = "/project";
const EMPTY: &str = "";
const MODULE: &str = "VALUE = 1\n";

fn python_reducers() -> PluginReducers {
    PluginReducers {
        graph_reducers: vec![Box::new(PythonReducer::new())],
        ..PluginReducers::empty()
    }
}

fn build_with(files: &[(&str, &str)], reducers: PluginReducers) -> GraphBuildResult {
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
    let (result, _timing) = FactsPipelineBuilder::new()
        .with_pipeline(compose_pipeline(&SollConfig::default(), reducers))
        .build(&input, &mut ReducerCache::new());
    result
}

fn build(files: &[(&str, &str)]) -> GraphBuildResult {
    build_with(files, python_reducers())
}

fn tests_directory_on_sys_path(
    _root: &Path,
    _tracked: &[&str],
    _vfs: &dyn Vfs,
    _cache: &mut ReducerCache,
) -> SysPathLookup {
    Box::new(|path| {
        if path.starts_with("tests/") {
            vec!["tests".to_string()].into()
        } else {
            PythonRootSet::default()
        }
    })
}

fn build_with_tests_directory_on_sys_path(files: &[(&str, &str)]) -> GraphBuildResult {
    let reducer = PythonReducer::with_sys_path(tests_directory_on_sys_path);
    build_with(
        files,
        PluginReducers {
            graph_reducers: vec![Box::new(reducer)],
            ..PluginReducers::empty()
        },
    )
}

fn edges_of(result: &GraphBuildResult, importer: &str) -> Vec<(String, EdgeKind)> {
    let importer = result
        .interner
        .lookup(importer)
        .map(FileId::new)
        .expect("the importer is in the graph");
    let mut edges: Vec<(String, EdgeKind)> = result
        .graph
        .imports(importer)
        .map(|edge| (edge.to.resolve(&result.interner).to_string(), edge.kind))
        .collect();
    edges.sort_unstable_by(|left, right| left.0.cmp(&right.0));
    edges.dedup();
    edges
}

fn targets_of(result: &GraphBuildResult, importer: &str) -> Vec<String> {
    edges_of(result, importer)
        .into_iter()
        .map(|(target, _kind)| target)
        .collect()
}

fn unresolved_reports(result: &GraphBuildResult) -> Vec<String> {
    result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::UnresolvedImport)
        .map(|diagnostic| {
            let location = diagnostic.location.expect("a location");
            format!(
                "{}:{}:{} {}",
                diagnostic.file.as_deref().unwrap_or("-"),
                location.line,
                location.column,
                diagnostic.message
            )
        })
        .collect()
}

#[allow(clippy::disallowed_methods)]
fn has_node(result: &GraphBuildResult, path: &str) -> bool {
    result.graph.nodes().any(|node| node.path.as_str() == path)
}

#[test]
fn import_a_b_c_edges_to_each_init_and_leaf() {
    let result = build(&[
        ("a/__init__.py", EMPTY),
        ("a/b/__init__.py", EMPTY),
        ("a/b/c.py", MODULE),
        ("main.py", "import a.b.c\n"),
    ]);

    assert_eq!(
        edges_of(&result, "main.py"),
        [
            ("a/__init__.py".to_string(), EdgeKind::Resolved),
            ("a/b/__init__.py".to_string(), EdgeKind::Resolved),
            ("a/b/c.py".to_string(), EdgeKind::Resolved),
        ]
    );
}

#[test]
fn no_edge_to_own_package_init() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("pkg/a.py", "from pkg import b\n"),
        ("pkg/b.py", MODULE),
    ]);

    assert_eq!(targets_of(&result, "pkg/a.py"), ["pkg/b.py"]);
}

#[test]
fn two_from_names_same_dir_give_two_edges() {
    let result = build(&[
        ("a/__init__.py", EMPTY),
        ("a/x.py", MODULE),
        ("a/y.py", MODULE),
        ("one.py", "from a import x\n"),
        ("two.py", "from a import y\n"),
        ("both.py", "from a import x\nfrom a import y\n"),
    ]);

    assert_eq!(targets_of(&result, "one.py"), ["a/__init__.py", "a/x.py"]);
    assert_eq!(targets_of(&result, "two.py"), ["a/__init__.py", "a/y.py"]);
    assert_eq!(
        targets_of(&result, "both.py"),
        ["a/__init__.py", "a/x.py", "a/y.py"]
    );
}

#[test]
fn type_checking_import_no_edge() {
    let result = build(&[
        ("a.py", MODULE),
        ("b.py", MODULE),
        (
            "main.py",
            "from typing import TYPE_CHECKING\n\nimport b\n\nif TYPE_CHECKING:\n    import a\n",
        ),
    ]);

    assert_eq!(targets_of(&result, "main.py"), ["b.py"]);
}

#[test]
fn function_level_import_edge() {
    let result = build(&[
        ("a.py", MODULE),
        (
            "main.py",
            "def run():\n    import a\n\n    return a.VALUE\n",
        ),
    ]);

    assert_eq!(targets_of(&result, "main.py"), ["a.py"]);
}

#[test]
fn relative_import_edges_to_each_sibling_module() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        (
            "pkg/a.py",
            "from . import b\nfrom .c import VALUE\nfrom .sub import d\n",
        ),
        ("pkg/b.py", MODULE),
        ("pkg/c.py", MODULE),
        ("pkg/sub/__init__.py", EMPTY),
        ("pkg/sub/d.py", MODULE),
    ]);

    assert_eq!(
        targets_of(&result, "pkg/a.py"),
        [
            "pkg/b.py",
            "pkg/c.py",
            "pkg/sub/__init__.py",
            "pkg/sub/d.py"
        ]
    );
}

#[test]
fn star_import_edges_to_each_submodule() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("pkg/x.py", MODULE),
        ("pkg/y.py", MODULE),
        ("main.py", "from pkg import *\n"),
    ]);

    assert_eq!(
        targets_of(&result, "main.py"),
        ["pkg/__init__.py", "pkg/x.py", "pkg/y.py"]
    );
}

#[test]
fn literal_dynamic_import_edges_have_the_dynamic_kind() {
    let result = build(&[
        ("plugins/__init__.py", EMPTY),
        ("plugins/csv.py", MODULE),
        (
            "loader.py",
            "import importlib\n\nreader = importlib.import_module(\"plugins.csv\")\n",
        ),
    ]);

    assert_eq!(
        edges_of(&result, "loader.py"),
        [
            ("plugins/__init__.py".to_string(), EdgeKind::Dynamic),
            ("plugins/csv.py".to_string(), EdgeKind::Dynamic),
        ]
    );
}

#[test]
fn mock_patch_edges_to_each_existing_prefix() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("pkg/settings.py", "DEBUG = False\n"),
        ("pkg/svc/__init__.py", EMPTY),
        ("pkg/svc/client.py", "def fetch():\n    return 1\n"),
        (
            "tests/test_client.py",
            "from unittest import mock\n\n\ndef test_fetch():\n    with mock.patch(\"pkg.svc.client.fetch\"):\n        pass\n",
        ),
        (
            "tests/test_settings.py",
            "def test_debug(monkeypatch):\n    monkeypatch.setattr(\"pkg.settings.DEBUG\", True)\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_client.py"),
        [
            "pkg/__init__.py",
            "pkg/svc/__init__.py",
            "pkg/svc/client.py"
        ]
    );
    assert_eq!(
        targets_of(&result, "tests/test_settings.py"),
        ["pkg/__init__.py", "pkg/settings.py"]
    );
}

#[test]
fn bounded_prefix_edges_to_each_module() {
    let result = build(&[
        ("plugins/__init__.py", EMPTY),
        ("plugins/csv.py", MODULE),
        ("plugins/json.py", MODULE),
        ("plugins/deep/__init__.py", EMPTY),
        ("plugins/deep/xml.py", MODULE),
        ("unrelated.py", MODULE),
        (
            "loader.py",
            "import importlib\n\n\ndef load(name):\n    return importlib.import_module(f\"plugins.{name}\")\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "loader.py"),
        [
            "plugins/__init__.py",
            "plugins/csv.py",
            "plugins/deep/__init__.py",
            "plugins/deep/xml.py",
            "plugins/json.py",
        ]
    );
    assert!(unresolved_reports(&result).is_empty());
}

#[test]
fn bounded_table_edges_to_each_entry_that_is_a_module() {
    let result = build(&[
        ("plugins/__init__.py", EMPTY),
        ("plugins/csv.py", MODULE),
        ("plugins/json.py", MODULE),
        ("plugins/xml.py", MODULE),
        (
            "loader.py",
            "import importlib\n\nREADERS = {\"csv\": \"plugins.csv\", \"json\": \"plugins.json\"}\n\n\ndef load(kind):\n    return importlib.import_module(READERS[kind])\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "loader.py"),
        ["plugins/__init__.py", "plugins/csv.py", "plugins/json.py"]
    );
    assert!(unresolved_reports(&result).is_empty());
}

#[test]
fn bounded_anchor_edges_to_each_module_of_the_top_level_package() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        (
            "pkg/sub/loader.py",
            "import importlib\n\n\ndef load(name):\n    return importlib.import_module(\".\" + name, package=__package__)\n",
        ),
        ("pkg/a.py", MODULE),
        ("pkg/sub/__init__.py", EMPTY),
        ("pkg/sub/b.py", MODULE),
        ("other/x.py", MODULE),
    ]);

    assert_eq!(
        targets_of(&result, "pkg/sub/loader.py"),
        ["pkg/a.py", "pkg/sub/b.py"]
    );
}

#[test]
fn bounded_anchor_in_a_namespace_package_edges_to_each_module_below_the_root_directory() {
    let result = build(&[
        (
            "tools/gen/loader.py",
            "import importlib\n\n\ndef load(name):\n    return importlib.import_module(\".\" + name, package=__package__)\n",
        ),
        ("tools/gen/a.py", MODULE),
        ("tools/other/b.py", MODULE),
        ("lib/c.py", MODULE),
    ]);

    assert_eq!(
        targets_of(&result, "tools/gen/loader.py"),
        ["tools/gen/a.py", "tools/other/b.py"]
    );
}

#[test]
fn file_dir_read_creates_data_node_and_edge() {
    let result = build(&[
        ("tests/data/case.json", "{}"),
        (
            "tests/test_data.py",
            "from pathlib import Path\n\n\ndef test_case():\n    assert (Path(__file__).parent / \"data\" / \"case.json\").read_text()\n",
        ),
    ]);

    assert!(has_node(&result, "tests/data/case.json"));
    assert_eq!(
        targets_of(&result, "tests/test_data.py"),
        ["tests/data/case.json"]
    );
}

#[test]
fn working_directory_read_edges_to_the_file_below_a_directory_above_the_importer() {
    let result = build(&[
        ("services/api/tests/data/case.json", "{}"),
        ("tests/data/other.json", "{}"),
        (
            "services/api/tests/test_case.py",
            "def test_case():\n    with open(\"tests/data/case.json\") as handle:\n        assert handle.read()\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "services/api/tests/test_case.py"),
        ["services/api/tests/data/case.json"]
    );
}

#[test]
fn module_file_read_edges_to_the_data_file_of_the_package() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("pkg/data/a.json", "{}"),
        (
            "tests/test_pkg.py",
            "from pathlib import Path\n\nimport pkg\n\n\ndef test_data():\n    assert (Path(pkg.__file__).parent / \"data\" / \"a.json\").read_text()\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_pkg.py"),
        ["pkg/__init__.py", "pkg/data/a.json"]
    );
}

#[test]
fn directory_reference_edges_to_each_file_below_the_directory() {
    let result = build(&[
        ("tests/cases/one.json", "{}"),
        ("tests/cases/deep/two.json", "{}"),
        ("tests/other.json", "{}"),
        (
            "tests/test_cases.py",
            "from pathlib import Path\n\nCASES = open(Path(__file__).parent / \"cases\")\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_cases.py"),
        ["tests/cases/deep/two.json", "tests/cases/one.json"]
    );
}

#[test]
fn name_in_two_roots_edges_to_both() {
    let result = build(&[
        ("services/a/pyproject.toml", "[project]\nname = \"a\"\n"),
        ("services/a/common.py", MODULE),
        ("services/a/main.py", "import common\n"),
        ("services/b/pyproject.toml", "[project]\nname = \"b\"\n"),
        ("services/b/common.py", MODULE),
    ]);

    assert_eq!(
        targets_of(&result, "services/a/main.py"),
        ["services/a/common.py", "services/b/common.py"]
    );
}

#[test]
fn script_directory_is_an_import_root() {
    let result = build(&[
        ("scripts/helper.py", "def run():\n    return 1\n"),
        (
            "scripts/tool.py",
            "import helper\n\nif __name__ == \"__main__\":\n    helper.run()\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "scripts/tool.py"),
        ["scripts/helper.py"]
    );
}

#[test]
fn script_directory_is_no_import_root_for_a_file_outside_it() {
    let result = build(&[
        ("scripts/helper.py", MODULE),
        (
            "scripts/tool.py",
            "import helper\n\nif __name__ == \"__main__\":\n    print(helper.VALUE)\n",
        ),
        ("scripts/nested/job.py", "import helper\n"),
        ("service/main.py", "import helper\n"),
    ]);

    assert_eq!(
        targets_of(&result, "scripts/nested/job.py"),
        ["scripts/helper.py"]
    );
    assert_eq!(
        targets_of(&result, "service/main.py"),
        ["scripts/helper.py"]
    );
    assert_eq!(
        unresolved_reports(&result),
        [
            "service/main.py:1:1 cannot resolve 'helper' from 'service/main.py': \
          the repository has a package or module with this name in a directory that is not a root"
        ]
    );
}

#[test]
fn sys_path_insert_directory_is_an_import_root() {
    let result = build(&[
        ("tests/lib/helper.py", MODULE),
        (
            "tests/test_helper.py",
            "import os\nimport sys\n\nsys.path.insert(0, os.path.join(os.path.dirname(__file__), \"lib\"))\n\nimport helper\n",
        ),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_helper.py"),
        ["tests/lib/helper.py"]
    );
}

#[test]
fn missing_first_party_submodule_reports_reason() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("main.py", "import os\n\nimport pkg.missing\n"),
    ]);

    assert_eq!(
        unresolved_reports(&result),
        ["main.py:3:1 cannot resolve 'pkg.missing' from 'main.py': \
          the repository has no module `pkg.missing`"]
    );
    assert_eq!(targets_of(&result, "main.py"), ["pkg/__init__.py"]);
}

#[test]
fn import_os_gets_no_unresolved_placeholder() {
    let result = build(&[
        ("local.py", MODULE),
        (
            "main.py",
            "import os\nimport json.decoder\nfrom collections import abc\n\nimport local\n",
        ),
    ]);

    assert_eq!(targets_of(&result, "main.py"), ["local.py"]);
    assert_eq!(result.graph.external_node_count(), 0);
    assert!(unresolved_reports(&result).is_empty());
}

#[test]
fn python_imports_stay_out_of_the_specifier_loop() {
    let result = build_with(
        &[
            ("pkg/__init__.py", EMPTY),
            (
                "pkg/a.py",
                "import os\n\nfrom . import b\nfrom pkg import b\n",
            ),
            ("pkg/b.py", MODULE),
        ],
        PluginReducers::empty(),
    );

    assert_eq!(result.graph.edge_count(), 0);
    assert_eq!(result.graph.external_node_count(), 0);
    assert!(unresolved_reports(&result).is_empty());
}

#[test]
fn runner_sys_path_directory_is_an_import_root_for_its_files() {
    let files = [
        ("tests/helpers.py", MODULE),
        ("tests/test_x.py", "import helpers\n"),
        ("service/main.py", "import helpers\n"),
    ];

    let without_runner = build(&files);
    let with_runner = build_with_tests_directory_on_sys_path(&files);

    assert_eq!(
        unresolved_reports(&without_runner),
        [
            "service/main.py:1:1 cannot resolve 'helpers' from 'service/main.py': \
          the repository has a package or module with this name in a directory that is not a root",
            "tests/test_x.py:1:1 cannot resolve 'helpers' from 'tests/test_x.py': \
          the repository has a package or module with this name in a directory that is not a root"
        ]
    );
    assert_eq!(
        targets_of(&with_runner, "tests/test_x.py"),
        ["tests/helpers.py"]
    );
    assert_eq!(
        targets_of(&with_runner, "service/main.py"),
        ["tests/helpers.py"]
    );
    assert_eq!(
        unresolved_reports(&with_runner),
        [
            "service/main.py:1:1 cannot resolve 'helpers' from 'service/main.py': \
          the repository has a package or module with this name in a directory that is not a root"
        ]
    );
}

#[test]
fn run_module_edges_to_the_main_module_of_the_package() {
    let result = build(&[
        ("tool/__init__.py", EMPTY),
        ("tool/__main__.py", MODULE),
        ("tool/other.py", MODULE),
        ("run.py", "import runpy\n\nrunpy.run_module(\"tool\")\n"),
        (
            "spawn.py",
            "import subprocess\nimport sys\n\nsubprocess.run([sys.executable, \"-m\", \"tool\"])\n",
        ),
        (
            "load.py",
            "import importlib\n\nimportlib.import_module(\"tool\")\n",
        ),
    ]);

    let init_and_main = [
        ("tool/__init__.py".to_string(), EdgeKind::Dynamic),
        ("tool/__main__.py".to_string(), EdgeKind::Dynamic),
    ];
    assert_eq!(edges_of(&result, "run.py"), init_and_main);
    assert_eq!(edges_of(&result, "spawn.py"), init_and_main);
    assert_eq!(targets_of(&result, "load.py"), ["tool/__init__.py"]);
}

#[test]
fn test_literal_that_names_a_module_edges_to_that_module() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        ("pkg/jobs.py", MODULE),
        (
            "tests/test_jobs.py",
            "def test_job(run):\n    assert run(\"pkg.jobs\")\n",
        ),
        ("tools/names.py", "JOB = \"pkg.jobs\"\n"),
    ]);

    assert_eq!(
        targets_of(&result, "tests/test_jobs.py"),
        ["pkg/__init__.py", "pkg/jobs.py"]
    );
    assert!(targets_of(&result, "tools/names.py").is_empty());
}

#[test]
fn test_literal_that_names_a_repository_path_edges_to_each_file_at_that_path() {
    let result = build(&[
        ("tests/data/case.json", "{}"),
        ("tests/data/cases/one.json", "{}"),
        ("tests/data/cases/two.json", "{}"),
        ("tests/conftest.py", "CASE = \"data/case.json\"\n"),
        (
            "tests/test_case.py",
            "def test_case(load):\n    assert load(\"tests/data/case.json\")\n",
        ),
        (
            "tests/unit/test_cases.py",
            "def test_cases(load_each):\n    assert load_each(\"../data/cases\")\n",
        ),
    ]);

    assert!(has_node(&result, "tests/data/case.json"));
    assert_eq!(
        targets_of(&result, "tests/conftest.py"),
        ["tests/data/case.json"]
    );
    assert_eq!(
        targets_of(&result, "tests/test_case.py"),
        ["tests/data/case.json"]
    );
    assert_eq!(
        targets_of(&result, "tests/unit/test_cases.py"),
        ["tests/data/cases/one.json", "tests/data/cases/two.json"]
    );
}

#[test]
fn test_literal_that_names_nothing_in_the_repository_gets_no_edge_and_no_report() {
    let result = build(&[
        ("pkg/__init__.py", EMPTY),
        (
            "tests/test_text.py",
            "MODULE_NAME = \"other.missing\"\nDATA = \"data/missing.json\"\n",
        ),
    ]);

    assert!(targets_of(&result, "tests/test_text.py").is_empty());
    assert!(unresolved_reports(&result).is_empty());
}

fn fact_with_literal(path: &str, literal: &str, interner: &mut Interner) -> FileFact {
    let path = RootRelativePath::new(path.to_string());
    let file_id = FileId::from_root_relative(&path, interner);
    let mut annotations = Annotations::new();
    annotations.set(
        &PYTHON_TEST_LITERALS,
        &vec![PythonTestLiteral {
            value: literal.to_string(),
            start: 0,
            end: 0,
        }],
    );
    FileFact {
        file_id,
        path,
        category: FileCategory::Source(Language::Python),
        content_hash: ContentHash::from_bytes(literal.as_bytes()),
        parsed: ParsedFile {
            file_id,
            imports: Vec::new(),
            exports: Vec::new(),
            annotations: annotations.clone(),
        },
        annotations,
    }
}

fn literal_targets_of_each_importer(
    importers: &[&str],
    tracked: &[&str],
    literal: &str,
) -> Vec<(String, Vec<String>)> {
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    for importer in importers {
        facts.insert(fact_with_literal(importer, literal, &mut interner));
    }
    let file_set: FxHashSet<String> = tracked.iter().map(|path| path.to_string()).collect();
    let mut graph = ImportGraph::new();
    let mut diagnostics = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let mut ctx = ReducerContext {
        graph: &mut graph,
        facts: &facts,
        interner: &mut interner,
        vfs: &fs,
        root: Path::new(ROOT),
        diagnostics: &mut diagnostics,
        topology: &topology,
        file_set: Some(&file_set),
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    PythonReducer::new().reduce(&mut ctx);
    importers
        .iter()
        .map(|importer| {
            let id = FileId::new(interner.intern(importer));
            let mut targets: Vec<String> = graph
                .imports(id)
                .map(|edge| edge.to.resolve(&interner).to_string())
                .collect();
            targets.sort_unstable();
            (importer.to_string(), targets)
        })
        .collect()
}

#[test]
fn literal_in_a_production_file_gives_no_edge() {
    let importers = ["pkg/runner.py", "tests/conftest.py", "tests/test_jobs.py"];
    let tracked = [
        "pkg/__init__.py",
        "pkg/jobs.py",
        "pkg/runner.py",
        "tests/conftest.py",
        "tests/test_jobs.py",
    ];

    let targets = literal_targets_of_each_importer(&importers, &tracked, "pkg.jobs");

    let module = vec!["pkg/__init__.py".to_string(), "pkg/jobs.py".to_string()];
    assert_eq!(
        targets,
        [
            ("pkg/runner.py".to_string(), Vec::new()),
            ("tests/conftest.py".to_string(), module.clone()),
            ("tests/test_jobs.py".to_string(), module),
        ]
    );
}

#[allow(clippy::disallowed_methods)]
fn directory_dependencies_of(result: &GraphBuildResult, importer: &str) -> Vec<String> {
    result
        .graph
        .nodes()
        .find(|node| node.path.as_str() == importer)
        .expect("the importer is in the graph")
        .annotations
        .get(&PYTHON_DIRECTORY_DEPENDENCIES)
        .unwrap_or_default()
}

fn files_in(directory: &str, count: usize) -> Vec<(String, &'static str)> {
    (0..count)
        .map(|index| (format!("{directory}/case_{index:02}.json"), "{}"))
        .collect()
}

fn build_with_files(fixed: &[(&str, &str)], generated: &[(String, &str)]) -> GraphBuildResult {
    let files: Vec<(&str, &str)> = fixed
        .iter()
        .copied()
        .chain(
            generated
                .iter()
                .map(|(path, content)| (path.as_str(), *content)),
        )
        .collect();
    build(&files)
}

const TEST_THAT_READS_DATA: (&str, &str) = (
    "tests/test_data.py",
    "def test_data(read_all):\n    assert read_all(\"data\")\n",
);

#[test]
fn test_literal_that_names_a_wide_directory_gives_a_directory_dependency_and_no_edges() {
    let data = files_in("tests/data", DIRECTORY_EDGE_LIMIT + 1);

    let result = build_with_files(&[TEST_THAT_READS_DATA], &data);

    assert!(targets_of(&result, "tests/test_data.py").is_empty());
    assert_eq!(
        directory_dependencies_of(&result, "tests/test_data.py"),
        ["tests/data"]
    );
    assert!(!has_node(&result, "tests/data/case_00.json"));
}

#[test]
fn test_literal_that_names_a_narrow_directory_keeps_one_edge_for_each_file() {
    let data = files_in("tests/data", DIRECTORY_EDGE_LIMIT);

    let result = build_with_files(&[TEST_THAT_READS_DATA], &data);

    let expected: Vec<String> = data.into_iter().map(|(path, _content)| path).collect();
    assert_eq!(targets_of(&result, "tests/test_data.py"), expected);
    assert!(directory_dependencies_of(&result, "tests/test_data.py").is_empty());
}

#[test]
fn test_literal_dot_gives_the_repository_root_as_a_directory_dependency() {
    let data = files_in("pkg/data", DIRECTORY_EDGE_LIMIT + 1);
    let reads_the_root = (
        "tests/test_tree.py",
        "def test_tree(read_all):\n    assert read_all(\".\")\n",
    );

    let result = build_with_files(&[reads_the_root], &data);

    assert!(targets_of(&result, "tests/test_tree.py").is_empty());
    assert_eq!(
        directory_dependencies_of(&result, "tests/test_tree.py"),
        [""]
    );
}

#[test]
fn test_literal_that_names_a_file_keeps_its_edge_next_to_a_directory_dependency() {
    let data = files_in("tests/data", DIRECTORY_EDGE_LIMIT + 1);
    let reads_both = (
        "tests/test_both.py",
        "def test_both(read):\n    assert read(\"data\")\n    assert read(\"tests/data/case_03.json\")\n",
    );

    let result = build_with_files(&[reads_both], &data);

    assert_eq!(
        targets_of(&result, "tests/test_both.py"),
        ["tests/data/case_03.json"]
    );
    assert_eq!(
        directory_dependencies_of(&result, "tests/test_both.py"),
        ["tests/data"]
    );
}

const TEST_THAT_PASSES_A_FILE_NAME: (&str, &str) = (
    "tests/test_case.py",
    "from tests.utils import load\n\n\ndef test_case():\n    assert load(\"case.json\")\n",
);

#[test]
fn helper_that_reads_a_path_prefix_with_a_parameter_depends_on_the_prefix_directory() {
    let result = build(&[
        ("tests/__init__.py", EMPTY),
        (
            "tests/utils.py",
            "import json\nfrom pathlib import Path\n\nDATA = Path(__file__).parent / \"data\"\n\n\ndef load(name):\n    return json.loads((DATA / name).read_text())\n",
        ),
        ("tests/data/case.json", "{}"),
        TEST_THAT_PASSES_A_FILE_NAME,
    ]);

    assert_eq!(
        directory_dependencies_of(&result, "tests/utils.py"),
        ["tests/data"]
    );
}

#[test]
fn helper_that_opens_an_os_path_join_with_a_parameter_depends_on_the_prefix_directory() {
    let result = build(&[
        ("tests/__init__.py", EMPTY),
        (
            "tests/utils.py",
            "import os\n\nHERE = os.path.dirname(os.path.abspath(__file__))\n\n\ndef load(name):\n    with open(os.path.join(HERE, \"fixtures\", name)) as handle:\n        return handle.read()\n",
        ),
        ("tests/fixtures/case.json", "{}"),
        TEST_THAT_PASSES_A_FILE_NAME,
    ]);

    assert_eq!(
        directory_dependencies_of(&result, "tests/utils.py"),
        ["tests/fixtures"]
    );
}

#[test]
fn helper_with_a_parameter_prefix_outside_the_repository_gets_no_directory_dependency() {
    let result = build(&[
        ("tests/__init__.py", EMPTY),
        (
            "tests/utils.py",
            "import json\nfrom pathlib import Path\n\nDATA = Path(__file__).parent / \"data\"\n\n\ndef load(name):\n    return json.loads((DATA / name).read_text())\n",
        ),
        TEST_THAT_PASSES_A_FILE_NAME,
    ]);

    assert!(directory_dependencies_of(&result, "tests/utils.py").is_empty());
}

#[test]
fn helper_that_joins_a_suffix_to_a_parameter_keeps_its_edges_and_depends_on_the_base_directory() {
    let result = build(&[
        ("tests/__init__.py", EMPTY),
        (
            "tests/utils.py",
            "import json\nimport os\n\nBASE = os.path.join(os.path.dirname(__file__), \"data\")\n\n\ndef load(name):\n    with open(os.path.join(BASE, name + \".json\")) as handle:\n        return json.load(handle)\n",
        ),
        ("tests/data/case.json", "{}"),
        TEST_THAT_PASSES_A_FILE_NAME,
    ]);

    assert_eq!(
        targets_of(&result, "tests/utils.py"),
        ["tests/data/case.json"]
    );
    assert_eq!(
        directory_dependencies_of(&result, "tests/utils.py"),
        ["tests/data"]
    );
}

#[test]
fn literal_in_a_module_named_with_the_test_suffix_gives_an_edge() {
    let importers = ["pkg/x_test.py"];
    let tracked = ["pkg/__init__.py", "pkg/jobs.py", "pkg/x_test.py"];

    let targets = literal_targets_of_each_importer(&importers, &tracked, "pkg.jobs");

    assert_eq!(
        targets,
        [("pkg/x_test.py".to_string(), vec!["pkg/jobs.py".to_string()])]
    );
}

#[test]
fn directory_edge_limit_is_sixteen_files() {
    let sixteen = files_in("tests/data", 16);
    let seventeen = files_in("tests/data", 17);

    let narrow = build_with_files(&[TEST_THAT_READS_DATA], &sixteen);
    let wide = build_with_files(&[TEST_THAT_READS_DATA], &seventeen);

    assert_eq!(targets_of(&narrow, "tests/test_data.py").len(), 16);
    assert!(directory_dependencies_of(&narrow, "tests/test_data.py").is_empty());
    assert!(targets_of(&wide, "tests/test_data.py").is_empty());
    assert_eq!(
        directory_dependencies_of(&wide, "tests/test_data.py"),
        ["tests/data"]
    );
}
