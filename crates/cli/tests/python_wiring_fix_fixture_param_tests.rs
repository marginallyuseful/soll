//! A test that reads through a fixture parameter is selected when the fixture returns a changed path.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_DATA: &str = "data/x.txt";
const READING_TEST: &str = "tests/test_a.py";
const TEMPORARY_TEST: &str = "tests/test_b.py";
const DATADIR_FIXTURE: &str = "@pytest.fixture\ndef datadir():\n    return DATA\n";
const DATA_CONSTANT: &str = "DATA = Path(__file__).parent.parent / \"data\"\n";
const PYTEST_IMPORT: &str = "import pytest\nfrom pathlib import Path\n";

const COMMON_FILES: [(&str, &str); 5] = [
    ("fixtures/__init__.py", ""),
    ("tests/__init__.py", ""),
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    (CHANGED_DATA, "one\n"),
    (
        READING_TEST,
        "def test_a(datadir):\n    assert (datadir / \"x.txt\").read_text() == \"one\\n\"\n",
    ),
];

fn data_fixture_module() -> String {
    format!("{PYTEST_IMPORT}\n{DATA_CONSTANT}\n\n{DATADIR_FIXTURE}")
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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let overridden = |path: &str| files.iter().any(|(name, _)| *name == path);
    let common = COMMON_FILES.iter().filter(|(path, _)| !overridden(path));
    for (path, content) in common.chain(files) {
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

fn selected_test_files(repository: &TempDir) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", CHANGED_DATA])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|project| project["testFiles"].as_array().into_iter().flatten())
        .filter_map(|file| file.as_str().map(str::to_string))
        .collect()
}

fn assert_selects(repository: &TempDir, test: &str) {
    let selected = selected_test_files(repository);
    assert!(selected.iter().any(|file| file == test), "{selected:?}");
}

fn assert_skips(repository: &TempDir, test: &str) {
    let selected = selected_test_files(repository);
    assert!(!selected.iter().any(|file| file == test), "{selected:?}");
}

#[test]
fn fixture_module_loaded_by_the_plugin_option_selects_the_reading_test() {
    let module = data_fixture_module();
    let repository = repository(&[
        (
            "pytest.ini",
            "[pytest]\npythonpath = .\naddopts = -p fixtures.data\n",
        ),
        ("fixtures/data.py", module.as_str()),
    ]);

    assert_selects(&repository, READING_TEST);
}

#[test]
fn fixture_module_loaded_by_pytest_plugins_selects_the_reading_test() {
    let module = data_fixture_module();
    let repository = repository(&[
        ("fixtures/data.py", module.as_str()),
        (
            "tests/conftest.py",
            "pytest_plugins = [\"fixtures.data\"]\n",
        ),
    ]);

    assert_selects(&repository, READING_TEST);
}

#[test]
fn fixture_module_named_import_in_conftest_selects_the_reading_test() {
    let module = data_fixture_module();
    let repository = repository(&[
        ("fixtures/data.py", module.as_str()),
        ("tests/conftest.py", "from fixtures.data import datadir\n"),
    ]);

    assert_selects(&repository, READING_TEST);
}

#[test]
fn conftest_fixture_returning_an_imported_constant_selects_the_reading_test() {
    let conftest = format!("{PYTEST_IMPORT}from pkg.settings import DATA_DIR\n\n\n@pytest.fixture\ndef datadir():\n    return DATA_DIR\n");
    let repository = repository(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/settings.py",
            "from pathlib import Path\n\nDATA_DIR = Path(__file__).parent.parent / \"data\"\n",
        ),
        ("tests/conftest.py", conftest.as_str()),
    ]);

    assert_selects(&repository, READING_TEST);
}

#[test]
fn conftest_fixture_with_the_data_literal_selects_the_reading_test() {
    let conftest = data_fixture_module();
    let repository = repository(&[("tests/conftest.py", conftest.as_str())]);

    assert_selects(&repository, READING_TEST);
}

#[test]
fn test_that_reads_through_a_temporary_path_fixture_is_not_selected() {
    let repository = repository(&[(
        TEMPORARY_TEST,
        "def test_b(tmp_path):\n    (tmp_path / \"y\").write_text(\"a\")\n    assert (tmp_path / \"y\").read_text() == \"a\"\n",
    )]);

    assert_skips(&repository, TEMPORARY_TEST);
}
