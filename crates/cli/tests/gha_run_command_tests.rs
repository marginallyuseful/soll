use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: (&str, &str) = (
    ".github/workflows/ci.yml",
    "on: push\njobs:\n  followed:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cd site && bun scripts/scan.ts\n  chained:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cd site; cd scripts && sh helper.sh\n  later:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cd site && sh scripts/gone.sh\n  dynamic:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cd \"$DIR\" && bun scripts/absent.ts\n  nested:\n    runs-on: ubuntu-latest\n    steps:\n      - run: cd scripts && sh helper.sh\n        working-directory: site\n  plain:\n    runs-on: ubuntu-latest\n    steps:\n      - run: bash tools/run.sh\n",
);

const FILES: [(&str, &str); 7] = [
    WORKFLOW,
    (
        ".github/actions/build/action.yml",
        "name: build\nruns:\n  using: composite\n  steps:\n    - run: cargo build\n      shell: bash\n",
    ),
    ("site/scripts/scan.ts", "export {};\n"),
    ("site/scripts/helper.sh", "exit 0\n"),
    ("tools/run.sh", "exit 0\n"),
    ("tools/other.sh", "exit 0\n"),
    ("scripts/keep.sh", "exit 0\n"),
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
fn a_cd_in_the_command_line_gives_no_diagnostic_for_a_file_below_that_folder() {
    let envelope = affected("tools/other.sh");
    let messages = error_messages(&envelope);
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(messages[0].contains("site/scripts/gone.sh"), "{messages:?}");
}

#[test]
fn change_of_a_script_below_the_cd_folder_selects_the_job() {
    let envelope = affected("site/scripts/scan.ts");
    assert_eq!(affected_jobs(&envelope), vec!["followed"], "{envelope}");
}

#[test]
fn two_cd_commands_and_a_working_directory_add_up() {
    let envelope = affected("site/scripts/helper.sh");
    assert_eq!(
        affected_jobs(&envelope),
        vec!["chained", "nested"],
        "{envelope}"
    );
}

#[test]
fn a_cd_to_a_path_with_an_expression_gives_no_edge_and_no_diagnostic_after_it() {
    let envelope = affected("scripts/keep.sh");
    assert!(
        !affected_jobs(&envelope).contains(&"dynamic".to_string()),
        "{envelope}"
    );
    let messages = error_messages(&envelope);
    assert!(
        messages.iter().all(|message| !message.contains("absent")),
        "{messages:?}"
    );
}

#[test]
fn a_step_without_cd_keeps_its_edge() {
    let envelope = affected("tools/run.sh");
    assert_eq!(affected_jobs(&envelope), vec!["plain"], "{envelope}");
}

#[test]
fn bare_words_of_a_composite_action_give_no_resolved_edge_and_no_diagnostic() {
    let repository = repository();
    let action = ".github/actions/build/action.yml";
    let envelope = run_soll(repository.path(), &["--changed", "tools/other.sh"]);
    let messages = error_messages(&envelope);
    assert!(
        messages
            .iter()
            .all(|message| !message.contains("'cargo'") && !message.contains("'build'")),
        "{messages:?}"
    );
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", action, "--no-cache"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let inspected: Value = serde_json::from_slice(&output.stdout).expect("a JSON envelope");
    let resolved: Vec<&Value> = inspected["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == action && edge["kind"] != "Unresolved")
        .collect();
    assert!(resolved.is_empty(), "{resolved:?}");
}
