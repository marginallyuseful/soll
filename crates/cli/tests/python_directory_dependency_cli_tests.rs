//! `soll affected pytest` for a test module that reads a wide directory as a whole.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const ROOT: &str = ".";
const WIDE_DIRECTORY_FILES: usize = 20;
const CHANGE_BELOW_THE_DIRECTORY: &str = "snapshots/nested/case_07.txt";
const CHANGE_OUTSIDE_THE_DIRECTORY: &str = "app/other.py";
const TEST_OF_THE_DIRECTORY: &str = "tests/test_snapshots.py";
const TEST_OF_THE_ROOT: &str = "tests/test_tree.py";
const TEST_OF_OTHER: &str = "tests/test_other.py";

const BASE: [(&str, &str); 5] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("app/__init__.py", ""),
    (CHANGE_OUTSIDE_THE_DIRECTORY, "def other():\n    return 1\n"),
    (
        TEST_OF_OTHER,
        "from app.other import other\n\n\ndef test_other():\n    assert other() == 1\n",
    ),
    (
        TEST_OF_THE_DIRECTORY,
        "from pathlib import Path\n\n\ndef test_snapshots():\n    assert list(Path(\"snapshots\").rglob(\"*.txt\"))\n",
    ),
];

const READS_THE_ROOT: (&str, &str) = (
    TEST_OF_THE_ROOT,
    "from pathlib import Path\n\n\ndef test_tree():\n    assert list(Path(\".\").rglob(\"*.txt\"))\n",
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

fn snapshot_files() -> Vec<(String, String)> {
    (0..WIDE_DIRECTORY_FILES)
        .map(|index| {
            (
                format!("snapshots/nested/case_{index:02}.txt"),
                format!("case {index}\n"),
            )
        })
        .collect()
}

fn repository_with(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fixed = BASE
        .iter()
        .chain(extra)
        .map(|(path, content)| (path.to_string(), content.to_string()));
    for (path, content) in fixed.chain(snapshot_files()) {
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

fn files_with_errors(envelope: &Value) -> Vec<&str> {
    envelope["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error["file"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn change_below_a_wide_directory_selects_the_test_that_reads_it() {
    let repository = repository_with(&[]);

    let envelope = affected_pytest(repository.path(), CHANGE_BELOW_THE_DIRECTORY);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_DIRECTORY]);
    assert!(
        !files_with_errors(&envelope).contains(&CHANGE_BELOW_THE_DIRECTORY),
        "{}",
        envelope["errors"]
    );
}

#[test]
fn change_outside_a_wide_directory_does_not_select_the_test_that_reads_it() {
    let repository = repository_with(&[]);

    let envelope = affected_pytest(repository.path(), CHANGE_OUTSIDE_THE_DIRECTORY);

    assert_eq!(test_files(&envelope), [TEST_OF_OTHER]);
}

#[test]
fn change_anywhere_selects_the_test_that_reads_the_repository_root() {
    let repository = repository_with(&[READS_THE_ROOT]);

    let below = affected_pytest(repository.path(), CHANGE_BELOW_THE_DIRECTORY);
    let outside = affected_pytest(repository.path(), CHANGE_OUTSIDE_THE_DIRECTORY);

    assert_eq!(
        test_files(&below),
        [TEST_OF_THE_DIRECTORY, TEST_OF_THE_ROOT]
    );
    assert_eq!(test_files(&outside), [TEST_OF_OTHER, TEST_OF_THE_ROOT]);
}

#[test]
fn change_to_a_module_that_a_file_below_the_directory_imports_selects_the_test() {
    let repository = repository_with(&[
        (
            "snapshots/nested/render.py",
            "from app.other import other\n",
        ),
        ("snapshots/nested/__init__.py", ""),
        ("snapshots/__init__.py", ""),
    ]);

    let envelope = affected_pytest(repository.path(), CHANGE_OUTSIDE_THE_DIRECTORY);

    assert_eq!(
        test_files(&envelope),
        [TEST_OF_OTHER, TEST_OF_THE_DIRECTORY]
    );
}
