//! A read through a helper parameter does not taint the file when the parameter name is a temporary fixture name.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_FILE: &str = "data/x.txt";
const HELPER_TEST: &str = "tests/test_helper.py";

const COMMON_FILES: [(&str, &str); 4] = [
    ("tests/__init__.py", ""),
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    (CHANGED_FILE, "one\n"),
    ("src/__init__.py", ""),
];

const TMP_PATH_HELPER: &str =
    "def lint(tmp_path):\n    return (tmp_path / \"a.txt\").read_text()\n";
const TMP_PATH_CALLER: &str = "\n\ndef test_lint(tmp_path):\n    (tmp_path / \"a.txt\").write_text(\"a\")\n    assert lint(tmp_path) == \"a\"\n";
const REPOSITORY_TMP_PATH_FIXTURE: &str = "from pathlib import Path\n\nimport pytest\n\n\n@pytest.fixture\ndef tmp_path():\n    return Path(__file__).parent.parent / \"data\"\n";
const WORK_DIR_FIXTURE: &str =
    "import pytest\n\n\n@pytest.fixture\ndef work_dir(tmp_path):\n    return tmp_path / \"w\"\n";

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
        .args(["affected", "pytest", "--changed", CHANGED_FILE])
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

fn module(helper: &str, caller: &str) -> String {
    format!("{helper}{caller}")
}

#[test]
fn helper_with_a_tmp_path_parameter_in_a_test_file_is_not_selected() {
    let content = module(TMP_PATH_HELPER, TMP_PATH_CALLER);
    let repository = repository(&[(HELPER_TEST, content.as_str())]);

    assert_skips(&repository, HELPER_TEST);
}

#[test]
fn helper_with_a_tmp_path_parameter_in_a_conftest_is_not_selected() {
    let conftest = format!("{WORK_DIR_FIXTURE}\n\n{TMP_PATH_HELPER}");
    let test = "from tests.conftest import lint\n\n\ndef test_lint(tmp_path):\n    (tmp_path / \"a.txt\").write_text(\"a\")\n    assert lint(tmp_path) == \"a\"\n";
    let repository = repository(&[
        ("tests/conftest.py", conftest.as_str()),
        (HELPER_TEST, test),
    ]);

    assert_skips(&repository, HELPER_TEST);
}

#[test]
fn helper_with_a_tmp_path_parameter_is_selected_when_the_repository_defines_tmp_path() {
    let content = module(TMP_PATH_HELPER, TMP_PATH_CALLER);
    let repository = repository(&[
        (HELPER_TEST, content.as_str()),
        ("tests/conftest.py", REPOSITORY_TMP_PATH_FIXTURE),
    ]);

    assert_selects(&repository, HELPER_TEST);
}

#[test]
fn helper_with_a_parameter_of_another_name_is_selected() {
    let content = "def load(path):\n    return path.read_text()\n\n\ndef test_load(tmp_path):\n    (tmp_path / \"a.txt\").write_text(\"a\")\n    assert load(tmp_path / \"a\") == \"a\"\n";
    let repository = repository(&[(HELPER_TEST, content)]);

    assert_selects(&repository, HELPER_TEST);
}

#[test]
fn helper_with_a_parameter_named_like_a_temporary_repository_fixture_is_not_selected() {
    let content = "def lint(work_dir):\n    return (work_dir / \"a.txt\").read_text()\n\n\ndef test_lint(work_dir):\n    (work_dir / \"a.txt\").write_text(\"a\")\n    assert lint(work_dir) == \"a\"\n";
    let repository = repository(&[
        (HELPER_TEST, content),
        ("tests/conftest.py", WORK_DIR_FIXTURE),
    ]);

    assert_skips(&repository, HELPER_TEST);
}

#[test]
fn helper_that_joins_a_tmp_path_with_a_parameter_is_selected() {
    let content = "def lint(tmp_path, name):\n    return (tmp_path / name).read_text()\n\n\ndef test_lint(tmp_path):\n    (tmp_path / \"a\").write_text(\"a\")\n    assert lint(tmp_path, \"a\") == \"a\"\n";
    let repository = repository(&[(HELPER_TEST, content)]);

    assert_selects(&repository, HELPER_TEST);
}
