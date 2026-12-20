//! An entry that collects a doctest file with an unread suffix runs all tests.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const UNREAD_DOCTEST_FILE: &str = "docs/usage.doctest";
const READ_DOCTEST_FILE: &str = "docs/usage.rst";
const CHANGED_MODULE: &str = "pkg/mod.py";
const DOCTEST: &str = ">>> from pkg.mod import f\n>>> f()\n1\n";

const PACKAGE: [(&str, &str); 2] = [
    ("pkg/__init__.py", ""),
    (CHANGED_MODULE, "def f():\n    return 1\n"),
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

fn repository(files: &[(&str, &str)]) -> TempDir {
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

fn project_with(files: &[(&str, &str)]) -> Value {
    let files: Vec<(&str, &str)> = PACKAGE.iter().chain(files).copied().collect();
    let repository = repository(&files);
    let envelope = affected_pytest(repository.path(), CHANGED_MODULE);
    let projects = envelope["data"]["projects"]
        .as_array()
        .unwrap_or_else(|| panic!("no projects: {envelope}"));
    assert_eq!(projects.len(), 1, "{envelope}");
    projects[0].clone()
}

#[test]
fn a_doctest_glob_file_with_an_unread_suffix_runs_all_tests_of_its_entry() {
    let project = project_with(&[
        (
            "pytest.ini",
            "[pytest]\npythonpath = .\naddopts = --doctest-glob=*.doctest\n",
        ),
        (UNREAD_DOCTEST_FILE, DOCTEST),
    ]);

    assert_eq!(project["runAll"], true, "{project}");
    assert!(
        project["reasons"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|reason| reason["kind"] == "doctestFileUnread"
                && reason["path"] == UNREAD_DOCTEST_FILE),
        "{project}"
    );
}

#[test]
fn a_doctest_glob_file_with_a_read_suffix_keeps_its_selection() {
    let project = project_with(&[
        (
            "pytest.ini",
            "[pytest]\npythonpath = .\naddopts = --doctest-glob=*.rst\n",
        ),
        (READ_DOCTEST_FILE, DOCTEST),
    ]);

    assert_eq!(project["runAll"], false, "{project}");
    assert_eq!(
        project["testFiles"],
        serde_json::json!([READ_DOCTEST_FILE]),
        "{project}"
    );
}
