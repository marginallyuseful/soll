use std::path::Path;
use std::process::Command;

use serde_json::Value;
use soll_facts::extract::MAX_TYPESCRIPT_PARSE_SIZE;
use tempfile::TempDir;

const OVERSIZED_TS: &str = "src/generated.ts";
const APP_TS: &str = "src/app.ts";
const RUNS: usize = 4;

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

fn repository_with_an_oversized_file(oversized_len: usize) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut oversized = String::from("export const generated = 1;\n");
    oversized.extend(std::iter::repeat_n(' ', oversized_len - oversized.len()));
    let files = [
        (OVERSIZED_TS, oversized),
        (
            APP_TS,
            "import { generated } from \"./generated\";\nexport const app = generated;\n"
                .to_string(),
        ),
    ];
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn error_messages(repository: &Path, args: &[&str]) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    let mut messages: Vec<String> = envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .map(|error| {
            format!(
                "{} {}",
                error["file"].as_str().unwrap_or("-"),
                error["message"].as_str().unwrap_or("-")
            )
        })
        .collect();
    messages.sort_unstable();
    messages
}

#[test]
fn large_source_cli_affected_reports_the_oversized_file_on_every_run() {
    let oversized_len = MAX_TYPESCRIPT_PARSE_SIZE + 1024;
    let repository = repository_with_an_oversized_file(oversized_len);

    let runs: Vec<Vec<String>> = (0..RUNS)
        .map(|_| error_messages(repository.path(), &["affected", "--changed", APP_TS]))
        .collect();

    let expected = vec![format!(
        "{OVERSIZED_TS} included {OVERSIZED_TS} without parsing \
         ({oversized_len} bytes exceeds {MAX_TYPESCRIPT_PARSE_SIZE} byte parse threshold)"
    )];
    for (run, messages) in runs.iter().enumerate() {
        assert_eq!(messages, &expected, "run {run}");
    }
}
