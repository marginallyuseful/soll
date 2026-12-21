//! Taint of a test file that declares `pytest_plugins`, by the place of the unresolved read.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const ROOT: &str = ".";
const UNRELATED_CHANGE: &str = "app/unrelated.py";
const GUARD: &str = "tests/test_guard.py";
const OTHER: &str = "tests/test_other.py";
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
