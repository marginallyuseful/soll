use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const UNKNOWN_KEY: &str = "[resolve]\nbogus = 1\n";
const SYNTAX_ERROR: &str = "[resolve\nfile-relative = true\n";

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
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

fn repository_with_config(config: &str) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    std::fs::write(repository.path().join("a.ts"), "export const a = 1;\n").expect("a.ts");
    std::fs::write(repository.path().join("soll.toml"), config).expect("soll.toml");
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "-q", "-m", "fixture"]);
    repository
}

fn run_soll(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn assert_config_error(args: &[&str], config: &str, expected_message: &str) {
    let repository = repository_with_config(config);

    let output = run_soll(repository.path(), args);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(!stderr.contains("panicked"), "{args:?}: {stderr}");
    assert_eq!(output.status.code(), Some(1), "{args:?}: {stderr}{stdout}");
    let envelope: Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!("{args:?}: stdout is not JSON ({e}): {stdout}{stderr}");
    });
    assert_eq!(envelope["ok"], Value::Bool(false), "{args:?}: {envelope}");
    assert_eq!(
        envelope["errors"][0]["code"],
        Value::String("INVALID_CONFIG".to_string()),
        "{args:?}: {envelope}"
    );
    let message = envelope["errors"][0]["message"].as_str().unwrap_or("");
    assert!(message.contains("soll.toml"), "{args:?}: {message}");
    assert!(message.contains("line"), "{args:?}: {message}");
    assert!(message.contains("column"), "{args:?}: {message}");
    assert!(message.contains(expected_message), "{args:?}: {message}");
}

#[test]
fn config_reports_an_unknown_key_without_a_panic() {
    assert_config_error(&["config"], UNKNOWN_KEY, "unknown field `bogus`");
}

#[test]
fn config_reports_a_syntax_error_without_a_panic() {
    assert_config_error(&["config"], SYNTAX_ERROR, "TOML parse error");
}

#[test]
fn affected_reports_an_unknown_key_without_a_panic() {
    assert_config_error(
        &["affected", "--no-cache", "--changed", "a.ts"],
        UNKNOWN_KEY,
        "unknown field `bogus`",
    );
}

#[test]
fn affected_reports_a_syntax_error_without_a_panic() {
    assert_config_error(
        &["affected", "--no-cache", "--changed", "a.ts"],
        SYNTAX_ERROR,
        "TOML parse error",
    );
}

#[test]
fn inspect_reports_an_unknown_key_without_a_panic() {
    assert_config_error(
        &["inspect", "--no-cache", "a.ts"],
        UNKNOWN_KEY,
        "unknown field `bogus`",
    );
}

#[test]
fn inspect_reports_a_syntax_error_without_a_panic() {
    assert_config_error(
        &["inspect", "--no-cache", "a.ts"],
        SYNTAX_ERROR,
        "TOML parse error",
    );
}

#[test]
fn check_reports_an_unknown_key_without_a_panic() {
    assert_config_error(
        &["check", "generated", "--no-cache"],
        UNKNOWN_KEY,
        "unknown field `bogus`",
    );
}

#[test]
fn inspect_paths_reports_a_broken_config_on_stderr_only() {
    let repository = repository_with_config(UNKNOWN_KEY);

    let output = run_soll(
        repository.path(),
        &["inspect", "--no-cache", "a.ts", "--format", "paths"],
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}{stdout}");
    assert_eq!(stdout, "");
    assert!(
        stderr.starts_with("error: failed to parse soll.toml"),
        "{stderr}"
    );
    assert!(stderr.contains("line 2, column 1"), "{stderr}");
    assert!(stderr.contains("unknown field `bogus`"), "{stderr}");
}
