use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: (&str, &str) = (
    ".github/workflows/ci.yml",
    "on: push\njobs:\n  bare:\n    runs-on: ubuntu-latest\n    steps:\n      - run: bash scripts/bare.sh\n  nested:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./build.sh && node ../shared/gen.mjs\n        working-directory: packages/app\n  defaults:\n    runs-on: ubuntu-latest\n    defaults:\n      run:\n        working-directory: tools\n    steps:\n      - run: sh lint.sh\n  outside:\n    runs-on: ubuntu-latest\n    steps:\n      - run: sh ../../escape.sh\n        working-directory: tools\n  matrix:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./build.sh\n        working-directory: ${{ matrix.dir }}\n  package:\n    runs-on: ubuntu-latest\n    steps:\n      - run: node app/bin/absent.js\n",
);

const FILES: [(&str, &str); 9] = [
    WORKFLOW,
    (
        "package.json",
        "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n",
    ),
    (
        "packages/app/package.json",
        "{\"name\":\"app\",\"version\":\"1.0.0\"}\n",
    ),
    ("packages/app/build.sh", "exit 0\n"),
    ("packages/shared/gen.mjs", "export {};\n"),
    ("scripts/bare.sh", "exit 0\n"),
    ("tools/lint.sh", "exit 0\n"),
    ("build.sh", "exit 0\n"),
    ("escape.sh", "exit 0\n"),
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

fn affected(changed: &str) -> Value {
    let repository = repository();
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true, "{envelope}");
    envelope
}

fn file_entry<'a>(envelope: &'a Value, path: &str) -> Option<&'a Value> {
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == path)
}

fn affected_jobs(envelope: &Value) -> Vec<String> {
    file_entry(envelope, WORKFLOW.0)
        .and_then(|file| file["annotations"]["gha.affected_jobs"].as_array())
        .map(|jobs| {
            jobs.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn change_of_a_script_that_a_step_runs_without_a_dot_slash_selects_the_job() {
    let envelope = affected("scripts/bare.sh");
    assert_eq!(affected_jobs(&envelope), vec!["bare"], "{envelope}");
}

#[test]
fn change_of_a_script_in_the_working_directory_of_a_step_selects_the_job() {
    let envelope = affected("packages/app/build.sh");
    assert_eq!(affected_jobs(&envelope), vec!["nested"], "{envelope}");
}

#[test]
fn change_of_a_parent_path_of_the_working_directory_selects_the_job() {
    let envelope = affected("packages/shared/gen.mjs");
    assert_eq!(affected_jobs(&envelope), vec!["nested"], "{envelope}");
}

#[test]
fn change_of_a_script_in_the_default_working_directory_selects_the_job() {
    let envelope = affected("tools/lint.sh");
    assert_eq!(affected_jobs(&envelope), vec!["defaults"], "{envelope}");
}

#[test]
fn path_outside_of_the_repository_gives_no_edge() {
    assert!(affected_jobs(&affected("escape.sh")).is_empty());
}

#[test]
fn an_expression_directory_resolves_the_token_from_the_root_when_the_file_exists() {
    let envelope = affected("build.sh");
    assert_eq!(affected_jobs(&envelope), vec!["matrix"], "{envelope}");
}

#[test]
fn token_that_starts_with_a_workspace_package_name_gives_no_error() {
    let envelope = affected("scripts/bare.sh");
    for key in ["errors", "warnings", "diagnostics"] {
        let value = &envelope[key];
        assert!(
            value.is_null() || value == &serde_json::json!([]),
            "{envelope}"
        );
    }
}
