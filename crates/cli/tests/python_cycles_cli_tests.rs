//! `soll check python-cycles` on synthetic Python repositories.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::TempDir;

const BASELINE_FILE: &str = "python-cycles.baseline.json";
const A_IMPORTS_B: (&str, &str) = ("a.py", "import b\n");
const B_IMPORTS_A: (&str, &str) = ("b.py", "import a\n");
const B_IMPORTS_A_IN_A_FUNCTION: (&str, &str) =
    ("b.py", "def use_a():\n    import a\n\n    return a\n");
const B_IMPORTS_A_FOR_TYPES: (&str, &str) = (
    "b.py",
    "from typing import TYPE_CHECKING\n\nif TYPE_CHECKING:\n    import a\n",
);
const CONFTEST_IMPORTS_TEST: (&str, &str) = ("conftest.py", "import test_a\n");
const TEST_READS_CONFTEST: (&str, &str) = (
    "test_a.py",
    "from pathlib import Path\n\nCONFTEST = (Path(__file__).parent / \"conftest.py\").read_text()\n",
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

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        std::fs::write(repository.path().join(path), content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn repository_with_baseline(files: &[(&str, &str)], baseline: &str) -> TempDir {
    let mut all_files = files.to_vec();
    all_files.push((BASELINE_FILE, baseline));
    repository_with(&all_files)
}

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn data(&self, field: &str) -> &Value {
        &self.envelope["data"][field]
    }
}

fn soll(repository: &Path, args: &[&str]) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    SollRun {
        exit_code: output.status.code(),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn strict_cycle_check(repository: &Path) -> SollRun {
    soll(repository, &["check", "python-cycles", "--strict"])
}

#[test]
fn function_level_import_cycle_fails() {
    let repository = repository_with(&[A_IMPORTS_B, B_IMPORTS_A_IN_A_FUNCTION]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([["a.py", "b.py"]]));
    assert_eq!(
        run.data("stale"),
        &json!([{ "cycle": ["a.py", "b.py"], "newFiles": ["a.py", "b.py"] }])
    );
}

#[test]
fn baselined_cycle_passes() {
    let repository = repository_with_baseline(
        &[A_IMPORTS_B, B_IMPORTS_A_IN_A_FUNCTION],
        &json!([["a.py", "b.py"]]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([["a.py", "b.py"]]));
    assert_eq!(run.data("stale"), &json!([]));
    assert_eq!(run.data("removable"), &json!([]));
}

#[test]
fn new_member_fails() {
    let repository = repository_with_baseline(
        &[
            ("a.py", "import b\nimport c\n"),
            B_IMPORTS_A,
            ("c.py", "import a\n"),
        ],
        &json!([["a.py", "b.py"]]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(
        run.data("stale"),
        &json!([{ "cycle": ["a.py", "b.py", "c.py"], "newFiles": ["c.py"] }])
    );
}

#[test]
fn merged_baseline_cycles_fail() {
    let repository = repository_with_baseline(
        &[
            ("a.py", "import b\n"),
            ("b.py", "import a\nimport c\n"),
            ("c.py", "import d\n"),
            ("d.py", "import c\nimport a\n"),
        ],
        &json!([["a.py", "b.py"], ["c.py", "d.py"]]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(
        run.data("stale"),
        &json!([{ "cycle": ["a.py", "b.py", "c.py", "d.py"], "newFiles": [] }])
    );
}

#[test]
fn type_checking_import_no_cycle() {
    let repository = repository_with(&[A_IMPORTS_B, B_IMPORTS_A_FOR_TYPES]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn conftest_edges_not_in_cycle() {
    let repository = repository_with(&[CONFTEST_IMPORTS_TEST, TEST_READS_CONFTEST]);
    let affected_by_conftest = soll(repository.path(), &["affected", "--changed", "conftest.py"]);
    let affected_files: Vec<&str> = affected_by_conftest.envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .collect();
    assert!(
        affected_files.contains(&"test_a.py"),
        "the test has no edge to conftest.py: {affected_files:?}"
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
}

#[test]
fn removed_cycle_is_removable_and_passes() {
    let repository = repository_with_baseline(
        &[A_IMPORTS_B, ("b.py", "VALUE = 1\n")],
        &json!([["a.py", "b.py"]]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([]));
    assert_eq!(run.data("stale"), &json!([]));
    assert_eq!(run.data("removable"), &json!([["a.py", "b.py"]]));
}

fn assert_baseline_error(run: &SollRun) {
    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.envelope["ok"], json!(false), "{}", run.envelope);
    assert_eq!(run.envelope["errors"][0]["code"], json!("INVALID_CONFIG"));
    let message = run.envelope["errors"][0]["message"].as_str().unwrap_or("");
    assert!(message.contains(BASELINE_FILE), "{message}");
}

#[test]
fn malformed_baseline_fails_with_a_message() {
    let repository = repository_with_baseline(&[A_IMPORTS_B, B_IMPORTS_A], "not json");

    assert_baseline_error(&strict_cycle_check(repository.path()));
}

#[test]
fn baseline_that_cannot_be_read_fails_with_a_message() {
    let repository = repository_with(&[A_IMPORTS_B, B_IMPORTS_A]);
    std::fs::create_dir(repository.path().join(BASELINE_FILE)).expect("a directory");

    assert_baseline_error(&strict_cycle_check(repository.path()));
}

#[test]
fn missing_baseline_is_an_empty_baseline() {
    let repository = repository_with(&[A_IMPORTS_B, B_IMPORTS_A]);

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(1), "{}", run.envelope);
    assert_eq!(run.envelope["ok"], json!(true), "{}", run.envelope);
    assert_eq!(run.data("stale")[0]["cycle"], json!(["a.py", "b.py"]));
}

#[test]
fn shrunk_cycle_passes_and_its_baseline_entry_is_removable() {
    let repository = repository_with_baseline(
        &[("a.py", "import b\n"), B_IMPORTS_A, ("c.py", "VALUE = 1\n")],
        &json!([["a.py", "b.py", "c.py"]]).to_string(),
    );

    let run = strict_cycle_check(repository.path());

    assert_eq!(run.exit_code, Some(0), "{}", run.envelope);
    assert_eq!(run.data("cycles"), &json!([["a.py", "b.py"]]));
    assert_eq!(run.data("stale"), &json!([]));
    assert_eq!(run.data("removable"), &json!([["a.py", "b.py", "c.py"]]));
}
