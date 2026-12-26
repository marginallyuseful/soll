use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const PACKAGE: (&str, &str) = ("package.json", "{\"name\":\"root\",\"private\":true}\n");
const TEST: (&str, &str) = (
    ".github/scripts/a.test.ts",
    "import { a } from './a';\nconsole.log(a);\n",
);
const SCRIPT: (&str, &str) = (".github/scripts/a.ts", "export const a = 1;\n");
const ROOT_SCRIPT: (&str, &str) = ("a.ts", "export const a = 2;\n");
const WORKFLOW: (&str, &str) = (
    ".github/workflows/ci.yml",
    "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: node .github/scripts/a.test.ts\n",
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

fn selected(repository: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn change_of_a_script_below_github_selects_the_test_that_imports_it() {
    let repository = repository(&[PACKAGE, TEST, SCRIPT]);
    let files = selected(repository.path(), SCRIPT.0);
    assert!(files.contains(TEST.0), "{files:?}");
}

#[test]
fn change_of_a_script_below_github_selects_the_test_with_a_root_script_of_the_same_name() {
    let repository = repository(&[PACKAGE, TEST, SCRIPT, ROOT_SCRIPT]);
    let files = selected(repository.path(), SCRIPT.0);
    assert!(files.contains(TEST.0), "{files:?}");
}

#[test]
fn change_of_a_script_below_github_selects_the_test_with_a_workflow_that_runs_it() {
    let repository = repository(&[PACKAGE, TEST, SCRIPT, ROOT_SCRIPT, WORKFLOW]);
    let files = selected(repository.path(), SCRIPT.0);
    assert!(files.contains(TEST.0), "{files:?}");
}
