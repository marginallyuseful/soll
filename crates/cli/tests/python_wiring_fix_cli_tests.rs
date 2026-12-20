//! `soll affected pytest` for a test module that reads the direct parent directory of a changed file.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const ROOT: &str = ".";
const WIDE_DIRECTORY_FILES: usize = 20;
const CHANGE_IN_THE_DIRECTORY: &str = "tests/cases/c03.json";
const TEST_OF_THE_DIRECTORY: &str = "tests/test_cases.py";

const BASE: [(&str, &str); 3] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    (
        TEST_OF_THE_DIRECTORY,
        "from pathlib import Path\n\n\ndef test_cases():\n    assert list(Path(\"tests/cases\").glob(\"*.json\"))\n",
    ),
    ("tests/test_other.py", "def test_other():\n    assert True\n"),
];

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

fn case_files() -> Vec<(String, String)> {
    (0..WIDE_DIRECTORY_FILES)
        .map(|index| {
            (
                format!("tests/cases/c{index:02}.json"),
                format!("{{\"case\": {index}}}\n"),
            )
        })
        .collect()
}

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let base = BASE
        .iter()
        .map(|(path, content)| (path.to_string(), content.to_string()));
    for (path, content) in base.chain(case_files()) {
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

fn affected_pytest(repository: &Path, changed: &str) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn test_files(envelope: &Value) -> Vec<&str> {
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
        .collect()
}

#[test]
fn change_in_the_directory_that_a_test_reads_selects_that_test() {
    let repository = repository();

    let envelope = affected_pytest(repository.path(), CHANGE_IN_THE_DIRECTORY);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_DIRECTORY]);
}
