use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const JOBS: &str = "on: push
jobs:
  across:
    runs-on: ubuntu-latest
    steps:
      - uses: ./.github/actions/local
      - run: |
          cd pkg
          node scripts/gen.js
  subshell:
    runs-on: ubuntu-latest
    steps:
      - run: |
          (cd pkg && make)
          node scripts/gen.js
  steps:
    runs-on: ubuntu-latest
    steps:
      - run: cd pkg
      - run: node scripts/gen.js
  dynamic:
    runs-on: ubuntu-latest
    steps:
      - run: |
          cd \"$DIR\"
          node scripts/gen.js
  plain:
    runs-on: ubuntu-latest
    steps:
      - run: node scripts/gen.js
";

const ACROSS_ONLY: &str = "on: push
jobs:
  across:
    runs-on: ubuntu-latest
    steps:
      - run: |
          cd pkg
          node scripts/gen.js
";

const LOCAL_ACTION: &str = "name: local
runs:
  using: composite
  steps:
    - run: exit 0
      shell: bash
";

fn with_root() -> TempDir {
    repository(&[
        (WORKFLOW, JOBS),
        (".github/actions/local/action.yml", LOCAL_ACTION),
        ("scripts/gen.js", "export {};\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
        ("pkg/Makefile", "all:\n"),
    ])
}

fn without_root() -> TempDir {
    repository(&[
        (WORKFLOW, ACROSS_ONLY),
        ("scripts/keep.sh", "exit 0\n"),
        ("pkg/scripts/gen.js", "export {};\n"),
    ])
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

fn run_soll(repository: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true);
    envelope
}

fn affected(repository: &TempDir, changed: &str) -> Value {
    run_soll(repository.path(), &["--changed", changed])
}

fn affected_jobs(envelope: &Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW)
        .and_then(|file| file["annotations"]["gha.affected_jobs"].as_array())
        .map(|jobs| {
            jobs.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn error_messages(envelope: &Value) -> Vec<String> {
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter_map(|error| error["message"].as_str())
        .map(str::to_string)
        .collect()
}

#[test]
fn change_of_the_script_below_a_cd_of_an_earlier_line_selects_the_job() {
    let envelope = affected(&with_root(), "pkg/scripts/gen.js");
    assert_eq!(affected_jobs(&envelope), vec!["across"], "{envelope}");
}

#[test]
fn change_of_the_root_script_does_not_select_the_job_with_the_cd() {
    let envelope = affected(&with_root(), "scripts/gen.js");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["dynamic", "plain", "steps", "subshell"],
        "{envelope}"
    );
}

#[test]
fn without_a_root_script_the_cd_of_an_earlier_line_gives_the_edge_and_no_diagnostic() {
    let repository = without_root();
    let envelope = affected(&repository, "pkg/scripts/gen.js");
    assert_eq!(affected_jobs(&envelope), vec!["across"], "{envelope}");
    let messages = error_messages(&affected(&repository, "scripts/keep.sh"));
    assert!(messages.is_empty(), "{messages:?}");
}

#[test]
fn a_cd_in_a_subshell_does_not_move_the_next_line() {
    let envelope = affected(&with_root(), "pkg/scripts/gen.js");
    assert!(
        !affected_jobs(&envelope).contains(&"subshell".to_string()),
        "{envelope}"
    );
}

#[test]
fn a_cd_does_not_reach_the_next_step() {
    let envelope = affected(&with_root(), "pkg/scripts/gen.js");
    assert!(
        !affected_jobs(&envelope).contains(&"steps".to_string()),
        "{envelope}"
    );
}

#[test]
fn a_cd_to_a_path_with_an_expression_keeps_the_edge_from_the_root_on_the_next_line() {
    let envelope = affected(&with_root(), "scripts/gen.js");
    assert!(
        affected_jobs(&envelope).contains(&"dynamic".to_string()),
        "{envelope}"
    );
}

#[test]
fn the_local_action_edge_of_the_job_with_the_cd_stays() {
    let envelope = affected(&with_root(), ".github/actions/local/action.yml");
    assert!(
        affected_jobs(&envelope).contains(&"across".to_string()),
        "{envelope}"
    );
}
