//! A fixture module outside a test-named file selects the test that reads through it.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_DATA: &str = "data/x.txt";
const SELECTED_TEST: &str = "tests/test_a.py";
const FIXTURE_FUNCTION: &str =
    "@pytest.fixture\ndef text(request):\n    return (DATA / request.param).read_text()\n";
const DATA_CONSTANT: &str = "DATA = Path(__file__).parent.parent / 'data'\n";
const PYTEST_IMPORT: &str = "import pytest\nfrom pathlib import Path\n";

const COMMON_FILES: [(&str, &str); 5] = [
    ("fixtures/__init__.py", ""),
    (CHANGED_DATA, "one\n"),
    (
        SELECTED_TEST,
        "import pytest\n\n\n@pytest.mark.parametrize('text', ['x.txt'], indirect=True)\ndef test_a(text):\n    assert text\n",
    ),
    ("tests/test_b.py", "def test_b():\n    assert True\n"),
    ("tests/__init__.py", ""),
];

fn fixture_module() -> String {
    format!("{PYTEST_IMPORT}\n{DATA_CONSTANT}\n\n{FIXTURE_FUNCTION}")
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
    for (path, content) in COMMON_FILES.iter().chain(files) {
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

fn selected_test_files(repository: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", CHANGED_DATA])
        .current_dir(repository)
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

fn assert_selects_the_reading_test(repository: &TempDir) {
    let selected = selected_test_files(repository.path());
    assert!(
        selected.iter().any(|file| file == SELECTED_TEST),
        "{selected:?}"
    );
}

#[test]
fn fixture_in_conftest_selects_the_reading_test() {
    let conftest = fixture_module();
    let repository = repository(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("tests/conftest.py", conftest.as_str()),
    ]);

    assert_selects_the_reading_test(&repository);
}

#[test]
fn fixture_module_loaded_by_the_plugin_option_selects_the_reading_test() {
    let module = fixture_module();
    let repository = repository(&[
        (
            "pytest.ini",
            "[pytest]\npythonpath = .\naddopts = -p fixtures.data\n",
        ),
        ("fixtures/data.py", module.as_str()),
    ]);

    assert_selects_the_reading_test(&repository);
}

#[test]
fn fixture_module_star_imported_in_conftest_selects_the_reading_test() {
    let module = fixture_module();
    let repository = repository(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("fixtures/data.py", module.as_str()),
        ("tests/conftest.py", "from fixtures.data import *\n"),
    ]);

    assert_selects_the_reading_test(&repository);
}

#[test]
fn fixture_module_named_import_in_conftest_selects_the_reading_test() {
    let module = fixture_module();
    let repository = repository(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("fixtures/data.py", module.as_str()),
        ("tests/conftest.py", "from fixtures.data import text\n"),
    ]);

    assert_selects_the_reading_test(&repository);
}
