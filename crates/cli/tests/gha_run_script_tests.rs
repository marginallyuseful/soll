use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: (&str, &str) = (
    ".github/workflows/ci.yml",
    "on: push\njobs:\n  setup:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./.github/actions/setup\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./scripts/t.sh --fast\n  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          echo start\n          ./scripts/lint.sh && echo done\n  nested:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./scripts/t.sh\n        working-directory: tools\n  missing:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ./scripts/absent.sh\n",
);

const ACTION: (&str, &str) = (
    ".github/actions/setup/action.yml",
    "runs:\n  using: composite\n  steps:\n    - run: ./scripts/setup.sh\n      shell: bash\n",
);

const FILES: [(&str, &str); 7] = [
    WORKFLOW,
    ACTION,
    ("scripts/t.sh", "exit 0\n"),
    ("scripts/lint.sh", "exit 0\n"),
    ("scripts/setup.sh", "exit 0\n"),
    ("tools/scripts/t.sh", "exit 0\n"),
    ("src/a.ts", "export const a = 1;\n"),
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
fn change_of_a_script_that_a_workflow_step_runs_selects_the_job() {
    let envelope = affected("scripts/t.sh");
    assert_eq!(affected_jobs(&envelope), vec!["test"], "{envelope}");
}

#[test]
fn change_of_a_script_in_a_multi_line_run_selects_the_job() {
    let envelope = affected("scripts/lint.sh");
    assert_eq!(affected_jobs(&envelope), vec!["lint"], "{envelope}");
}

#[test]
fn change_of_a_script_that_a_composite_action_runs_selects_the_action_and_the_job() {
    let envelope = affected("scripts/setup.sh");
    assert!(file_entry(&envelope, ACTION.0).is_some(), "{envelope}");
    assert_eq!(affected_jobs(&envelope), vec!["setup"], "{envelope}");
}

#[test]
fn change_of_a_local_action_still_selects_the_job_that_uses_it() {
    let envelope = affected(ACTION.0);
    assert_eq!(affected_jobs(&envelope), vec!["setup"], "{envelope}");
}

#[test]
fn step_with_a_working_directory_runs_the_script_of_that_directory() {
    let envelope = affected("tools/scripts/t.sh");
    assert_eq!(affected_jobs(&envelope), vec!["nested"], "{envelope}");
}

#[test]
fn run_path_without_a_file_in_an_existing_folder_gives_one_diagnostic() {
    let envelope = affected("scripts/t.sh");
    let errors = envelope["errors"].as_array().expect("errors");
    assert_eq!(errors.len(), 1, "{errors:?}");
    let message = errors[0]["message"].as_str().expect("a message");
    assert!(message.contains("scripts/absent.sh"), "{message}");
}
