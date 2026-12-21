//! Taint of a test file that declares `pytest_plugins`, by the place of the unresolved read.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const ROOT: &str = ".";
const UNRELATED_CHANGE: &str = "app/unrelated.py";
const GUARD: &str = "tests/test_guard.py";
const OTHER: &str = "tests/test_other.py";
const IMPORTER: &str = "tests/test_importer.py";
const PYTEST_INI: &str = "[pytest]\npythonpath = .\n";
const PASSING_TEST: &str = "def test_other():\n    assert True\n";

const DECLARES_PLUGINS: &str = "import os\n\npytest_plugins = [\"pytester\"]\n\n\n";
const UNRESOLVED_READ: &str = "open(os.environ[\"CONFIG\"]).read()";

const BASE: [(&str, &str); 4] = [
    ("pytest.ini", PYTEST_INI),
    ("app/__init__.py", ""),
    (UNRELATED_CHANGE, "def unrelated():\n    return 1\n"),
    (OTHER, PASSING_TEST),
];

const SCANNING_JAVASCRIPT_TEST: (&str, &str) = (
    "read.test.mjs",
    "import { readFileSync } from \"node:fs\";\n\nexport function read(name) {\n  return readFileSync(name, \"utf8\");\n}\n",
);

const COMPUTED_IMPORT_HELPER: (&str, &str) = (
    "app/helper.py",
    "import importlib\nimport os\n\n\ndef load():\n    return importlib.import_module(os.environ[\"X\"])\n",
);

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository_with(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in BASE.iter().chain(extra) {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn guard_with(body: &str) -> (&'static str, String) {
    (GUARD, format!("{DECLARES_PLUGINS}{body}"))
}

fn selected_by(repository: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true, "{envelope}");
    envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .find(|project| project["rootdir"] == ROOT)
        .unwrap_or_else(|| panic!("no root project in {}", envelope["data"]))["testFiles"]
        .as_array()
        .expect("the project has test files")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn resolved_targets(repository: &Path, from: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", from])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == from && edge["kind"] == "Resolved")
        .filter_map(|edge| edge["to"].as_str().map(str::to_string))
        .collect()
}

fn run_with_guard(guard_body: &str, changed: &str) -> Vec<String> {
    let (path, content) = guard_with(guard_body);
    let repository = repository_with(&[(path, content.as_str())]);
    selected_by(repository.path(), changed)
}

#[test]
fn read_in_a_test_function_selects_only_the_declaring_file() {
    let body = format!("def test_x():\n    assert {UNRESOLVED_READ}\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_test_method_selects_only_the_declaring_file() {
    let body =
        format!("class TestGuard:\n    def test_x(self):\n        assert {UNRESOLVED_READ}\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_at_module_level_selects_every_test_file() {
    let body = format!("SETTINGS = {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert SETTINGS\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_class_body_selects_every_test_file() {
    let body = format!(
        "class TestGuard:\n    SETTINGS = {UNRESOLVED_READ}\n\n    def test_x(self):\n        assert self.SETTINGS\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_module_level_code_calls_selects_every_test_file() {
    let body = format!(
        "def load():\n    return {UNRESOLVED_READ}\n\n\nSETTINGS = load()\n\n\ndef test_x():\n    assert SETTINGS\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_default_argument_of_a_test_function_selects_every_test_file() {
    let body = format!("def test_x(settings={UNRESOLVED_READ}):\n    assert settings\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_and_at_module_level_selects_every_test_file() {
    let body =
        format!("SETTINGS = {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert {UNRESOLVED_READ}\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn change_of_the_declaring_file_selects_every_test_file() {
    let body = format!("def test_x():\n    assert {UNRESOLVED_READ}\n");

    let selected = run_with_guard(&body, GUARD);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn tainted_helper_that_both_test_files_import_selects_both() {
    let (guard_path, guard_content) =
        guard_with("from app.helper import load\n\n\ndef test_x():\n    assert load\n");
    let repository = repository_with(&[
        COMPUTED_IMPORT_HELPER,
        (guard_path, guard_content.as_str()),
        (
            OTHER,
            "from app.helper import load\n\n\ndef test_other():\n    assert load\n",
        ),
    ]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn test_file_that_imports_the_declaring_file_is_selected() {
    let (guard_path, guard_content) =
        guard_with(&format!("def test_x():\n    assert {UNRESOLVED_READ}\n"));
    let repository = repository_with(&[
        (guard_path, guard_content.as_str()),
        (
            OTHER,
            "from tests.test_guard import test_x\n\n\ndef test_other():\n    assert test_x\n",
        ),
    ]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn warm_graph_cache_keeps_the_selection_of_a_test_function_read() {
    let body = format!("def test_x():\n    assert {UNRESOLVED_READ}\n");
    let (path, content) = guard_with(&body);
    let repository = repository_with(&[(path, content.as_str())]);

    let cold = selected_by(repository.path(), UNRELATED_CHANGE);
    let warm = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(cold, [GUARD]);
    assert_eq!(warm, cold);
}

fn seed_helper() -> String {
    format!("def seed():\n    return {UNRESOLVED_READ}\n\n\n")
}

fn guard_with_helper(rest: &str) -> String {
    format!("{}{rest}", seed_helper())
}

fn assert_each_case_selects(cases: &[(&str, String)], expected: &[&str]) {
    for (name, body) in cases {
        let selected = run_with_guard(body, UNRELATED_CHANGE);
        assert_eq!(selected, expected, "case: {name}");
    }
}

#[test]
fn read_in_a_helper_that_only_a_test_function_calls_selects_only_the_declaring_file() {
    let body = guard_with_helper("def test_x():\n    assert seed()\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_helper_that_import_time_code_references_selects_every_test_file() {
    let cases = [
        (
            "module-level call",
            guard_with_helper("SEEDED = seed()\n\n\ndef test_x():\n    assert SEEDED\n"),
        ),
        (
            "module-level bare name",
            guard_with_helper("HANDLERS = [seed]\n\n\ndef test_x():\n    assert HANDLERS\n"),
        ),
        (
            "class body",
            guard_with_helper(
                "class Holder:\n    VALUE = seed()\n\n\ndef test_x():\n    assert Holder\n",
            ),
        ),
        (
            "decorator",
            guard_with_helper(
                "def mark(value):\n    return lambda function: function\n\n\n@mark(seed())\ndef test_x():\n    assert True\n",
            ),
        ),
        (
            "default argument value",
            guard_with_helper("def test_x(value=seed()):\n    assert value\n"),
        ),
        (
            "annotation",
            guard_with_helper("def test_x(value: seed() = None):\n    assert True\n"),
        ),
    ];

    assert_each_case_selects(&cases, &[GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_import_time_code_reaches_through_another_helper_selects_every_test_file() {
    let body = guard_with_helper(
        "def prepare():\n    return seed()\n\n\nPREPARED = prepare()\n\n\ndef test_x():\n    assert PREPARED\n",
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_dynamic_access_can_reach_selects_every_test_file() {
    let test = "\n\ndef test_x():\n    assert True\n";
    let cases = [
        (
            "globals",
            guard_with_helper(&format!("globals()[\"seed\"]()\n{test}")),
        ),
        (
            "module through sys.modules",
            format!(
                "import sys\n\n{}getattr(sys.modules[__name__], \"seed\")()\n{test}",
                seed_helper()
            ),
        ),
        (
            "vars",
            guard_with_helper(&format!("vars()[\"seed\"]()\n{test}")),
        ),
        (
            "eval",
            guard_with_helper(&format!("eval(\"seed()\")\n{test}")),
        ),
        (
            "exec",
            guard_with_helper(&format!("exec(\"seed()\")\n{test}")),
        ),
        (
            "module-level __getattr__",
            guard_with_helper(&format!("def __getattr__(name):\n    return None\n{test}")),
        ),
    ];

    assert_each_case_selects(&cases, &[GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_another_file_imports_selects_every_test_file() {
    let guard = guard_with_helper("def test_x():\n    assert seed()\n");
    let importers = [
        (
            "from import",
            "from tests.test_guard import seed\n\n\ndef test_importer():\n    assert seed\n",
        ),
        (
            "module import",
            "import tests.test_guard\n\n\ndef test_importer():\n    assert tests.test_guard.seed\n",
        ),
    ];
    for (name, importer) in importers {
        let (path, content) = guard_with(&guard);
        let repository = repository_with(&[(path, content.as_str()), (IMPORTER, importer)]);

        let selected = selected_by(repository.path(), UNRELATED_CHANGE);

        assert_eq!(selected, [GUARD, IMPORTER, OTHER], "case: {name}");
    }
}

#[test]
fn read_in_a_test_only_helper_ignores_a_javascript_test_that_scans_the_package() {
    let guard = guard_with_helper("def test_x():\n    assert seed()\n");
    let (path, content) = guard_with(&guard);
    let repository = repository_with(&[(path, content.as_str()), SCANNING_JAVASCRIPT_TEST]);

    let javascript_edges = resolved_targets(repository.path(), SCANNING_JAVASCRIPT_TEST.0);
    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert!(
        javascript_edges.iter().any(|target| target == GUARD),
        "no edge from the JavaScript test to the guard: {javascript_edges:?}"
    );
    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_helper_that_a_python_test_file_imports_stays_import_time_beside_a_javascript_scan() {
    let guard = guard_with_helper("def test_x():\n    assert seed()\n");
    let (path, content) = guard_with(&guard);
    let repository = repository_with(&[
        (path, content.as_str()),
        (
            OTHER,
            "from tests.test_guard import seed\n\n\ndef test_other():\n    assert seed\n",
        ),
        SCANNING_JAVASCRIPT_TEST,
    ]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_function_nested_in_a_helper_follows_the_helper() {
    let helper = format!(
        "def seed():\n    def inner():\n        return {UNRESOLVED_READ}\n    return inner()\n\n\n"
    );
    let body = format!("{helper}def test_x():\n    assert seed()\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_method_of_a_class_that_only_a_test_function_uses_selects_only_the_declaring_file() {
    let body = format!(
        "class Seeder:\n    def run(self):\n        return {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert Seeder().run()\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_method_of_a_class_that_import_time_code_references_selects_every_test_file() {
    let class =
        format!("class Seeder:\n    def run(self):\n        return {UNRESOLVED_READ}\n\n\n");
    let test = "def test_x():\n    assert True\n";
    let cases = [
        (
            "instance at module level",
            format!("{class}SEEDER = Seeder()\n\n\n{test}"),
        ),
        (
            "decorated class",
            format!("def register(cls):\n    return cls\n\n\n@register\n{class}{test}"),
        ),
        (
            "base class of a test class",
            format!("{class}class TestX(Seeder):\n    pass\n\n\n{test}"),
        ),
    ];

    assert_each_case_selects(&cases, &[GUARD, OTHER]);
}

#[test]
fn read_in_a_fixture_that_a_test_function_names_as_a_parameter_selects_only_the_declaring_file() {
    let body = format!(
        "import pytest\n\n\n@pytest.fixture\ndef seeded():\n    return {UNRESOLVED_READ}\n\n\ndef test_x(seeded):\n    assert seeded\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}

#[test]
fn read_in_a_pytest_hook_selects_every_test_file() {
    let body = format!(
        "def pytest_generate_tests(metafunc):\n    return {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert True\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_a_test_function_default_argument_calls_selects_every_test_file() {
    let body = guard_with_helper(
        "def prepare():\n    return seed()\n\n\ndef test_x(value=prepare()):\n    assert value\n",
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_method_that_the_class_body_calls_selects_every_test_file() {
    let body = format!(
        "class Seeder:\n    def run(self):\n        return {UNRESOLVED_READ}\n\n    VALUE = run(None)\n\n\ndef test_x():\n    assert Seeder().run()\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_that_a_test_function_calls_at_import_time_selects_every_test_file() {
    let body = guard_with_helper("def test_x():\n    assert seed()\n\n\ntest_x()\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_that_module_level_code_calls_selects_every_test_file() {
    let body = format!("def test_x():\n    return {UNRESOLVED_READ}\n\n\nVALUE = test_x()\n");

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_that_a_decorator_calls_selects_every_test_file() {
    let body = format!(
        "def test_cases():\n    return [{UNRESOLVED_READ}]\n\n\n@pytest.mark.parametrize(\"v\", test_cases())\ndef test_y(v):\n    assert v\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_method_that_a_constructor_calls_selects_every_test_file() {
    let body = format!(
        "class TestG:\n    def __init__(self):\n        self.test_x()\n\n    def test_x(self):\n        return {UNRESOLVED_READ}\n\n\nTestG()\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_that_dynamic_access_can_reach_selects_every_test_file() {
    let body = format!(
        "import sys\n\n\ndef test_x():\n    return {UNRESOLVED_READ}\n\n\ngetattr(sys.modules[__name__], \"test_x\")()\n"
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_that_another_file_imports_selects_every_test_file() {
    let (path, content) = guard_with(&format!("def test_x():\n    assert {UNRESOLVED_READ}\n"));
    let importer =
        "from tests.test_guard import test_x\n\n\ndef test_importer():\n    assert test_x\n";
    let repository = repository_with(&[(path, content.as_str()), (IMPORTER, importer)]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, IMPORTER, OTHER]);
}

const RUN_NOW: &str = "def run_now(function):\n    function()\n    return function\n\n\n";
const IMPORTED_RUN_NOW: (&str, &str) = (
    "helpers.py",
    "def run_now(function):\n    function()\n    return function\n",
);

fn assert_selects_every_test_file(guard_body: &str) {
    let selected = run_with_guard(guard_body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_that_a_local_decorator_calls_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "{RUN_NOW}@run_now\ndef test_x():\n    return {UNRESOLVED_READ}\n"
    ));
}

#[test]
fn read_in_a_helper_that_a_decorator_calls_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "{RUN_NOW}@run_now\ndef seed():\n    return {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert seed()\n"
    ));
}

#[test]
fn read_in_a_test_method_that_a_decorator_calls_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "{RUN_NOW}class TestG:\n    @run_now\n    def test_x(self):\n        return {UNRESOLVED_READ}\n"
    ));
}

#[test]
fn read_in_a_method_of_a_test_class_that_a_decorator_calls_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "{RUN_NOW}@run_now\nclass TestG:\n    def test_x(self):\n        return {UNRESOLVED_READ}\n"
    ));
}

#[test]
fn read_in_a_body_that_an_imported_decorator_calls_selects_every_test_file() {
    let (path, content) = guard_with(&format!(
        "from helpers import run_now\n\n\n@run_now\ndef test_x():\n    return {UNRESOLVED_READ}\n"
    ));
    let repository = repository_with(&[IMPORTED_RUN_NOW, (path, content.as_str())]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

fn test_function_with_read() -> String {
    format!("def test_x():\n    return {UNRESOLVED_READ}\n\n\n")
}

#[test]
fn read_in_a_test_function_that_sys_getframe_can_reach_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "import sys\n\n\n{}sys._getframe(0).f_locals[\"test_x\"]()\n",
        test_function_with_read()
    ));
}

#[test]
fn read_in_a_test_function_that_inspect_currentframe_can_reach_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "import inspect\n\n\n{}inspect.currentframe().f_back.f_locals[\"test_x\"]()\n",
        test_function_with_read()
    ));
}

#[test]
fn read_in_a_test_function_that_inspect_stack_can_reach_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "import inspect\n\n\n{}inspect.stack()[0].frame.f_globals[\"test_x\"]()\n",
        test_function_with_read()
    ));
}

#[test]
fn read_in_a_body_with_an_allow_listed_decorator_selects_only_the_declaring_file() {
    let read = format!("    assert {UNRESOLVED_READ}\n");
    let cases = [
        (
            "pytest.mark with arguments",
            format!(
                "import pytest\n\n\n@pytest.mark.parametrize(\"v\", [1, 2])\n@pytest.mark.skipif(False, reason=\"synthetic\")\ndef test_x(v):\n{read}"
            ),
        ),
        (
            "mock.patch from unittest",
            format!(
                "from unittest import mock\n\n\n@mock.patch(\"os.getcwd\")\ndef test_x(patched):\n{read}"
            ),
        ),
        (
            "patch from unittest.mock",
            format!(
                "from unittest.mock import patch\n\n\n@patch(\"os.getcwd\")\n@patch.object(os, \"getcwd\")\n@patch.dict(os.environ, {{}})\ndef test_x(first, second):\n{read}"
            ),
        ),
        (
            "unittest.mock.patch.dict",
            format!(
                "import unittest.mock\n\n\n@unittest.mock.patch.dict(os.environ, {{}})\ndef test_x():\n{read}"
            ),
        ),
        (
            "fixture with arguments used by a test",
            format!(
                "import pytest\n\n\n@pytest.fixture(scope=\"module\")\ndef seeded():\n    return {UNRESOLVED_READ}\n\n\ndef test_x(seeded):\n    assert seeded\n"
            ),
        ),
        (
            "decorated test method",
            format!(
                "import pytest\n\n\nclass TestG:\n    @pytest.mark.skipif(False, reason=\"synthetic\")\n    def test_x(self):\n    {read}"
            ),
        ),
    ];

    assert_each_case_selects(&cases, &[GUARD]);
}

const IMPORTED_BASE: (&str, &str) = ("helpers.py", "class SomeBase:\n    pass\n");

fn class_test_with_read(header: &str) -> String {
    format!("{header}\n    def test_x(self):\n        assert {UNRESOLVED_READ}\n")
}

#[test]
fn read_in_a_method_of_a_class_with_a_metaclass_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "class Runner(type):\n    pass\n\n\n{}",
        class_test_with_read("class TestG(metaclass=Runner):")
    ));
}

#[test]
fn read_in_a_method_of_a_class_that_inherits_a_metaclass_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "class Runner(type):\n    pass\n\n\nclass Base(metaclass=Runner):\n    pass\n\n\n{}",
        class_test_with_read("class TestG(Base):")
    ));
}

#[test]
fn read_in_a_method_of_a_class_with_a_same_file_init_subclass_base_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "class Base:\n    def __init_subclass__(cls):\n        pass\n\n\n{}",
        class_test_with_read("class TestG(Base):")
    ));
}

#[test]
fn read_in_a_method_of_a_class_with_a_base_from_another_module_selects_every_test_file() {
    let (path, content) = guard_with(&format!(
        "from helpers import SomeBase\n\n\n{}",
        class_test_with_read("class TestG(SomeBase):")
    ));
    let repository = repository_with(&[IMPORTED_BASE, (path, content.as_str())]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_method_of_a_class_that_inherits_a_foreign_base_selects_every_test_file() {
    let (path, content) = guard_with(&format!(
        "from helpers import SomeBase\n\n\nclass Base(SomeBase):\n    pass\n\n\n{}",
        class_test_with_read("class TestG(Base):")
    ));
    let repository = repository_with(&[IMPORTED_BASE, (path, content.as_str())]);

    let selected = selected_by(repository.path(), UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD, OTHER]);
}

#[test]
fn read_in_a_helper_method_of_a_class_with_a_metaclass_selects_every_test_file() {
    assert_selects_every_test_file(&format!(
        "class Runner(type):\n    pass\n\n\nclass Helper(metaclass=Runner):\n    def seed(self):\n        return {UNRESOLVED_READ}\n\n\ndef test_x():\n    assert Helper().seed()\n"
    ));
}

#[test]
fn read_in_a_method_of_a_class_with_an_exempt_base_selects_only_the_declaring_file() {
    let cases = [
        (
            "unittest.TestCase",
            format!(
                "import unittest\n\n\n{}",
                class_test_with_read("class TestG(unittest.TestCase):")
            ),
        ),
        (
            "TestCase from unittest",
            format!(
                "from unittest import TestCase\n\n\n{}",
                class_test_with_read("class TestG(TestCase):")
            ),
        ),
        (
            "TestCase from unittest with an alias",
            format!(
                "from unittest import TestCase as Case\n\n\n{}",
                class_test_with_read("class TestG(Case):")
            ),
        ),
        ("object", class_test_with_read("class TestG(object):")),
        ("no base", class_test_with_read("class TestG:")),
    ];
    assert_each_case_selects(&cases, &[GUARD]);
}

#[test]
fn read_in_a_test_function_of_a_file_that_imports_itself_selects_every_test_file() {
    let read = test_function_with_read();
    let cases = [
        (
            "import with an alias",
            format!("import tests.test_guard as me\n\n\n{read}"),
        ),
        (
            "import without an alias",
            format!("import tests.test_guard\n\n\n{read}"),
        ),
        (
            "import of the bare stem",
            format!("import test_guard\n\n\n{read}"),
        ),
        (
            "from a package import the stem",
            format!("from tests import test_guard\n\n\n{read}"),
        ),
        (
            "from the module import a name",
            format!("from tests.test_guard import test_x\n\n\n{read}"),
        ),
        (
            "relative import of the stem",
            format!("from . import test_guard\n\n\n{read}"),
        ),
    ];

    assert_each_case_selects(&cases, &[GUARD, OTHER]);
}

#[test]
fn read_in_a_test_function_of_a_file_that_imports_another_module_selects_only_the_declaring_file() {
    let body = format!(
        "import tests.test_other as other\n\n\n{}",
        test_function_with_read()
    );

    let selected = run_with_guard(&body, UNRELATED_CHANGE);

    assert_eq!(selected, [GUARD]);
}
