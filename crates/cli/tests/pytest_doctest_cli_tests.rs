//! `soll affected pytest` selects each doctest item whose example imports a changed module.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const EMPTY: &str = "";
const ROOT: &str = ".";
const CHANGED_MODULE: &str = "calc/ops.py";
const PASSING_TEST: &str = "def test_passes():\n    assert True\n";
const DOCTEST_MODULES: &str = "[pytest]\naddopts = --doctest-modules\n";
const MODULE_WITH_EXAMPLE: &str = "def twice(value):\n    \"\"\"Doubles a value.\n\n    >>> from calc.ops import add\n    >>> add(2, 2)\n    4\n    \"\"\"\n    return value * 2\n";
const TEXT_WITH_EXAMPLE: &str =
    "Usage\n=====\n\n    >>> from calc.ops import add\n    >>> add(1, 1)\n    2\n";

fn library_with(files: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut all = vec![
        ("conftest.py", EMPTY),
        ("calc/__init__.py", EMPTY),
        (
            CHANGED_MODULE,
            "def add(left, right):\n    return left + right\n",
        ),
        ("tests/test_plain.py", PASSING_TEST),
    ];
    all.extend_from_slice(files);
    all
}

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

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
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

fn selected_after_a_change_of_the_module(files: &[(&'static str, &'static str)]) -> Vec<String> {
    let repository = repository_with(&library_with(files));
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", CHANGED_MODULE])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true, "{envelope}");
    let project = envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .find(|project| project["rootdir"] == ROOT)
        .unwrap_or_else(|| panic!("no root project in {envelope}"));
    assert_eq!(project["runAll"], false, "{project}");
    project["testFiles"]
        .as_array()
        .expect("the project has test files")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

#[test]
fn doctest_module_example_import_selects_the_module() {
    let selected = selected_after_a_change_of_the_module(&[
        ("pytest.ini", DOCTEST_MODULES),
        ("tests/helpers_doc.py", MODULE_WITH_EXAMPLE),
    ]);

    assert!(
        selected.iter().any(|path| path == "tests/helpers_doc.py"),
        "{selected:?}"
    );
    assert!(
        !selected.iter().any(|path| path == "tests/test_plain.py"),
        "{selected:?}"
    );
}

#[test]
fn doctest_in_conftest_selects_it() {
    let selected = selected_after_a_change_of_the_module(&[
        ("pytest.ini", DOCTEST_MODULES),
        ("tests/doc_tests/conftest.py", MODULE_WITH_EXAMPLE),
    ]);

    assert!(
        selected
            .iter()
            .any(|path| path == "tests/doc_tests/conftest.py"),
        "{selected:?}"
    );
}

#[test]
fn doctest_text_file_import_selects_it() {
    let selected =
        selected_after_a_change_of_the_module(&[("tests/test_notes.txt", TEXT_WITH_EXAMPLE)]);

    assert_eq!(selected, ["tests/test_notes.txt"]);
}

#[test]
fn doctest_glob_rst_import_selects_it() {
    let selected = selected_after_a_change_of_the_module(&[
        ("pytest.ini", "[pytest]\naddopts = --doctest-glob=*.rst\n"),
        ("docs/usage.rst", TEXT_WITH_EXAMPLE),
    ]);

    assert_eq!(selected, ["docs/usage.rst"]);
}

const VERSION_WITH_READ_EXAMPLE: &str = "def version():\n    \"\"\"Returns the version.\n\n    >>> open(\"data/v.txt\").read().strip()\n    '1.0'\n    \"\"\"\n";
const DYNAMIC_IMPORT_EXAMPLE: &str = "def load():\n    \"\"\"Loads a module.\n\n    >>> import importlib, os\n    >>> importlib.import_module(os.environ[\"M\"])\n    \"\"\"\n";

fn root_project_after(files: &[(&str, &str)], changed: &str) -> Value {
    let repository = repository_with(files);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true, "{envelope}");
    envelope
}

fn root_test_files(envelope: &Value) -> Vec<&str> {
    envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .find(|project| project["rootdir"] == ROOT)
        .unwrap_or_else(|| panic!("no root project in {envelope}"))["testFiles"]
        .as_array()
        .expect("the project has test files")
        .iter()
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn doctest_example_that_reads_a_file_selects_the_module() {
    let envelope = root_project_after(
        &[
            ("pytest.ini", DOCTEST_MODULES),
            ("app/__init__.py", EMPTY),
            ("app/version.py", VERSION_WITH_READ_EXAMPLE),
            (
                "app/other.py",
                "def read():\n    return open(\"data/v.txt\").read()\n",
            ),
            ("data/v.txt", "1.0\n"),
            ("tests/test_other.py", PASSING_TEST),
        ],
        "data/v.txt",
    );

    assert_eq!(
        root_test_files(&envelope),
        ["app/other.py", "app/version.py"]
    );
}

#[test]
fn doctest_example_with_a_class4_site_taints_the_module_and_reports_it() {
    let envelope = root_project_after(
        &[
            ("pytest.ini", DOCTEST_MODULES),
            ("app/__init__.py", EMPTY),
            ("app/dyn.py", DYNAMIC_IMPORT_EXAMPLE),
            ("app/other.py", "VALUE = 1\n"),
            ("tests/test_other.py", PASSING_TEST),
        ],
        "app/other.py",
    );

    assert!(
        root_test_files(&envelope).contains(&"app/dyn.py"),
        "{envelope}"
    );
    let reported: Vec<&str> = envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter_map(|error| error["file"].as_str())
        .collect();
    assert!(reported.contains(&"app/dyn.py"), "{envelope}");
}

const TEXT_WITH_READ_EXAMPLE: &str =
    "Version\n=======\n\n    >>> open(\"data/v.txt\").read().strip()\n    '1.0'\n";
const NOTES_TEXT: &str = "tests/test_notes.txt";

#[test]
fn doctest_text_example_that_reads_a_file_selects_the_text_file() {
    let envelope = root_project_after(
        &[
            (NOTES_TEXT, TEXT_WITH_READ_EXAMPLE),
            ("data/v.txt", "1.0\n"),
            ("tests/test_other.py", PASSING_TEST),
        ],
        "data/v.txt",
    );

    assert_eq!(root_test_files(&envelope), [NOTES_TEXT]);
}

const TEXT_WITH_DYNAMIC_IMPORT_EXAMPLE: &str =
    "Loader\n======\n\n    >>> import importlib, os\n    >>> importlib.import_module(os.environ[\"M\"])\n";
const TEXT_WITH_UNRESOLVED_READ_EXAMPLE: &str =
    "Reader\n======\n\n    >>> import os\n    >>> open(os.environ[\"F\"]).read()\n";
const DOCTEST_GLOB_RST: &str = "[pytest]\naddopts = --doctest-glob=*.rst\n";

fn reported_files(envelope: &Value) -> Vec<&str> {
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter_map(|error| error["file"].as_str())
        .collect()
}

fn root_project_after_a_change_of_other(extra: &[(&str, &str)]) -> Value {
    let mut files = vec![
        ("app/__init__.py", EMPTY),
        ("app/other.py", "VALUE = 1\n"),
        ("tests/test_other.py", PASSING_TEST),
    ];
    files.extend_from_slice(extra);
    root_project_after(&files, "app/other.py")
}

#[test]
fn doctest_text_example_with_a_class4_site_taints_the_text_file_and_reports_it() {
    let envelope =
        root_project_after_a_change_of_other(&[(NOTES_TEXT, TEXT_WITH_DYNAMIC_IMPORT_EXAMPLE)]);

    assert!(
        root_test_files(&envelope).contains(&NOTES_TEXT),
        "{envelope}"
    );
    assert!(
        reported_files(&envelope).contains(&NOTES_TEXT),
        "{envelope}"
    );
}

#[test]
fn doctest_text_example_with_an_unresolved_read_taints_the_text_file_and_reports_it() {
    let envelope =
        root_project_after_a_change_of_other(&[(NOTES_TEXT, TEXT_WITH_UNRESOLVED_READ_EXAMPLE)]);

    assert!(
        root_test_files(&envelope).contains(&NOTES_TEXT),
        "{envelope}"
    );
    assert!(
        reported_files(&envelope).contains(&NOTES_TEXT),
        "{envelope}"
    );
}

#[test]
fn doctest_glob_text_example_with_an_unresolved_read_taints_the_text_file_and_reports_it() {
    let envelope = root_project_after_a_change_of_other(&[
        ("pytest.ini", DOCTEST_GLOB_RST),
        ("docs/usage.rst", TEXT_WITH_UNRESOLVED_READ_EXAMPLE),
    ]);

    assert!(
        root_test_files(&envelope).contains(&"docs/usage.rst"),
        "{envelope}"
    );
    assert!(
        reported_files(&envelope).contains(&"docs/usage.rst"),
        "{envelope}"
    );
}

#[test]
fn text_file_without_examples_is_not_selected_by_a_change_elsewhere() {
    let envelope =
        root_project_after_a_change_of_other(&[(NOTES_TEXT, "Notes.\n"), ("README.md", "Hi.\n")]);

    assert_eq!(root_test_files(&envelope), Vec::<&str>::new());
    assert!(reported_files(&envelope).is_empty(), "{envelope}");
}

#[test]
fn doctest_text_example_that_reads_a_file_selects_the_text_file_in_a_project_without_python_files()
{
    let envelope = root_project_after(
        &[
            (NOTES_TEXT, TEXT_WITH_READ_EXAMPLE),
            ("data/v.txt", "1.0\n"),
        ],
        "data/v.txt",
    );

    assert_eq!(root_test_files(&envelope), [NOTES_TEXT]);
}

#[test]
fn project_with_only_plain_text_files_has_no_pytest_project() {
    let envelope = root_project_after(
        &[("README.md", "Hi.\n"), ("notes.txt", "Hi.\n")],
        "notes.txt",
    );

    assert_eq!(
        envelope["data"]["projects"],
        serde_json::json!([]),
        "{envelope}"
    );
}
