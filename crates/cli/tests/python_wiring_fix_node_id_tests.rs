//! Two test files with one node id keep that node id when one of them is selected.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_TEST: &str = "a/test_x.py";
const SHARED_NODE_ID: &str = "test_x.py::";

const FILES: [(&str, &str); 3] = [
    (
        "proj/pytest.ini",
        "[pytest]\ntestpaths = ../a ../b\naddopts = --import-mode=importlib\n",
    ),
    (CHANGED_TEST, "def test_x():\n    assert False\n"),
    ("b/test_x.py", "def test_x():\n    assert True\n"),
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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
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

fn affected_pytest(repository: &Path) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", CHANGED_TEST])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn arguments_of_the_project(envelope: &Value, rootdir: &str) -> Option<Vec<String>> {
    envelope["data"]["projects"]
        .as_array()?
        .iter()
        .find(|project| project["rootdir"] == rootdir)
        .map(|project| {
            project["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|argument| argument.as_str().map(str::to_string))
                .collect()
        })
}

#[test]
fn shared_node_id_is_not_deselected_when_one_file_with_it_is_selected() {
    let repository = repository();

    let envelope = affected_pytest(repository.path());

    let arguments = arguments_of_the_project(&envelope, "proj")
        .unwrap_or_else(|| panic!("no project for proj: {envelope}"));
    assert!(
        !arguments.iter().any(|argument| argument == SHARED_NODE_ID),
        "{envelope}"
    );
}
