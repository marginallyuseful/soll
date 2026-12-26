use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: (&str, &str) = (
    ".github/workflows/ci.yml",
    "on: push\njobs:\n  config:\n    runs-on: ubuntu-latest\n    steps:\n      - run: jq . settings.json\n  make:\n    runs-on: ubuntu-latest\n    steps:\n      - run: make -f Makefile test\n        working-directory: app\n  docker:\n    runs-on: ubuntu-latest\n    steps:\n      - run: docker build -f Dockerfile .\n  words:\n    runs-on: ubuntu-latest\n    steps:\n      - run: npm ci && python -c 'print(json.dumps(x))' && jq .reason f && cat missing.txt\n        working-directory: app\n  missing:\n    runs-on: ubuntu-latest\n    steps:\n      - run: bash scripts/gone.sh && bash nowhere/x.sh && ls tools/dir\n  removed:\n    runs-on: ubuntu-latest\n    steps:\n      - run: bash scripts/old.sh\n  dropped:\n    runs-on: ubuntu-latest\n    steps:\n      - run: jq . deleted.json\n  commented:\n    runs-on: ubuntu-latest\n    steps:\n      - run: |\n          # read README.md first\n          echo done # and README.md again\n  action:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./.github/actions/local\n      - run: cat .github/actions/local/action.yml\n",
);

const FILES: [(&str, &str); 13] = [
    WORKFLOW,
    ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
    ("settings.json", "{}\n"),
    ("Makefile", "all:\n"),
    ("Dockerfile", "FROM scratch\n"),
    ("app/Makefile", "test:\n"),
    ("app/notes.txt", "x\n"),
    ("scripts/old.sh", "exit 0\n"),
    ("scripts/other.sh", "exit 0\n"),
    (
        ".github/actions/local/action.yml",
        "name: act\nruns:\n  using: composite\n  steps:\n    - run: echo hello\n      shell: bash\n",
    ),
    ("README.md", "text\n"),
    ("deleted.json", "{}\n"),
    ("tools/dir/keep.txt", "x\n"),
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

fn affected(changed: &str) -> Value {
    run_soll(repository().path(), &["--changed", changed])
}

fn affected_after_delete(deleted: &str) -> Value {
    let repository = repository();
    std::fs::remove_file(repository.path().join(deleted)).expect("the file exists");
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "-q", "-m", "delete a file"]);
    run_soll(repository.path(), &["--base", "HEAD~1"])
}

fn affected_jobs(envelope: &Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW.0)
        .and_then(|file| file["annotations"]["gha.affected_jobs"].as_array())
        .map(|jobs| {
            jobs.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn summary(envelope: &Value) -> String {
    format!(
        "jobs {:?}, errors {:?}",
        affected_jobs(envelope),
        error_messages(envelope)
    )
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
fn change_of_a_file_that_a_step_names_without_a_slash_or_script_extension_selects_the_job() {
    let envelope = affected("settings.json");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["config"],
        "{}",
        summary(&envelope)
    );
}

#[test]
fn change_of_a_makefile_in_the_working_directory_selects_only_that_job() {
    let envelope = affected("app/Makefile");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["make"],
        "{}",
        summary(&envelope)
    );
    assert!(affected_jobs(&affected("Makefile")).is_empty());
}

#[test]
fn change_of_a_dockerfile_in_the_root_selects_the_job() {
    let envelope = affected("Dockerfile");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["docker"],
        "{}",
        summary(&envelope)
    );
}

#[test]
fn deleted_script_that_a_step_runs_selects_the_job() {
    let envelope = affected_after_delete("scripts/old.sh");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["removed"],
        "{}",
        summary(&envelope)
    );
}

#[test]
fn deleted_file_that_a_step_names_without_a_slash_selects_the_job() {
    let envelope = affected_after_delete("deleted.json");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["dropped"],
        "{}",
        summary(&envelope)
    );
}

#[test]
fn only_a_repository_path_without_a_file_gives_a_diagnostic() {
    let envelope = affected("scripts/other.sh");
    let messages = error_messages(&envelope);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("scripts/gone.sh"), "{messages:?}");
}

#[test]
fn local_action_of_main_stays_selected_with_a_run_token_of_the_same_path() {
    let envelope = affected(".github/actions/local/action.yml");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["action"],
        "{}",
        summary(&envelope)
    );
}

#[test]
fn file_name_in_a_shell_comment_gives_no_edge() {
    let envelope = affected("README.md");
    assert!(
        affected_jobs(&envelope).is_empty(),
        "{}",
        summary(&envelope)
    );
}
