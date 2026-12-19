use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const TRACKED_SOURCE: &str = "lib.ts";
const UNTRACKED_IMPORTER: &str = "untracked.test.ts";
const UNTRACKED_WITH_A_MISSING_IMPORT: &str = "untracked.broken.ts";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repo_with_untracked_importer() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    std::fs::write(root.join(TRACKED_SOURCE), "export const lib = 1;\n").unwrap();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    std::fs::write(
        root.join(UNTRACKED_IMPORTER),
        "import { lib } from './lib';\nconsole.log(lib);\n",
    )
    .unwrap();
    dir
}

fn soll_on_a_ci_runner(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .env("CI", "true")
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn affected_paths(envelope: &Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("no data.files in {envelope}"))
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_owned())
        .collect()
}

fn inspect_edges(envelope: &Value) -> Vec<(String, String)> {
    envelope["data"]["edges"]
        .as_array()
        .map(|edges| {
            edges
                .iter()
                .map(|edge| {
                    (
                        edge["from"].as_str().unwrap().to_owned(),
                        edge["to"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn paths(files: &[&str]) -> BTreeSet<String> {
    files.iter().map(|file| file.to_string()).collect()
}

#[test]
fn include_untracked_affected_selects_an_untracked_importer_on_a_ci_runner() {
    let repo = repo_with_untracked_importer();

    let envelope = soll_on_a_ci_runner(
        repo.path(),
        &[
            "affected",
            "--include-untracked",
            "--changed",
            TRACKED_SOURCE,
        ],
    );

    assert_eq!(
        affected_paths(&envelope),
        paths(&[TRACKED_SOURCE, UNTRACKED_IMPORTER])
    );
}

#[test]
fn include_untracked_inspect_shows_an_untracked_file_on_a_ci_runner() {
    let repo = repo_with_untracked_importer();

    let envelope = soll_on_a_ci_runner(
        repo.path(),
        &["inspect", UNTRACKED_IMPORTER, "--include-untracked"],
    );

    assert_eq!(
        inspect_edges(&envelope),
        vec![(UNTRACKED_IMPORTER.to_owned(), TRACKED_SOURCE.to_owned())]
    );
}

#[test]
fn include_untracked_absent_reads_tracked_files_only_on_a_ci_runner() {
    let repo = repo_with_untracked_importer();

    let envelope = soll_on_a_ci_runner(repo.path(), &["affected", "--changed", TRACKED_SOURCE]);

    assert_eq!(affected_paths(&envelope), paths(&[TRACKED_SOURCE]));
}

fn write_untracked_file_with_a_missing_import(root: &Path) {
    std::fs::write(
        root.join(UNTRACKED_WITH_A_MISSING_IMPORT),
        "import { gone } from './gone';\nconsole.log(gone);\n",
    )
    .unwrap();
}

fn files_with_a_diagnostic(envelope: &Value) -> BTreeSet<String> {
    assert_eq!(envelope["ok"], true, "the command failed: {envelope}");
    assert!(
        envelope["data"]["files"].is_array(),
        "no data.files in {envelope}"
    );
    envelope["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {envelope}"))
        .iter()
        .filter_map(|error| error["file"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn include_untracked_absent_discovers_tracked_files_only_on_a_ci_runner_without_a_base() {
    let repo = repo_with_untracked_importer();
    write_untracked_file_with_a_missing_import(repo.path());

    let affected = soll_on_a_ci_runner(repo.path(), &["affected"]);
    let inspect = soll_on_a_ci_runner(repo.path(), &["inspect", UNTRACKED_IMPORTER]);

    assert_eq!(files_with_a_diagnostic(&affected), paths(&[]));
    assert_eq!(inspect["errors"][0]["code"], "FILE_NOT_FOUND");
    assert_eq!(inspect_edges(&inspect), vec![]);
}

#[test]
fn include_untracked_affected_discovers_untracked_files_on_a_ci_runner_without_a_base() {
    let repo = repo_with_untracked_importer();
    write_untracked_file_with_a_missing_import(repo.path());

    let envelope = soll_on_a_ci_runner(repo.path(), &["affected", "--include-untracked"]);

    assert_eq!(
        files_with_a_diagnostic(&envelope),
        paths(&[UNTRACKED_WITH_A_MISSING_IMPORT])
    );
}

fn help_text(command: &str) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([command, "--help"])
        .output()
        .expect("spawn soll binary");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn include_untracked_help_of_affected_names_each_case_that_reads_tracked_files_only() {
    let help = help_text("affected");

    assert!(
        help.contains(
            "Without this flag, discovery reads only git-tracked files when `--base` or \
             `--changed` is given, or when a CI environment is detected."
        ),
        "{help}"
    );
}

#[test]
fn include_untracked_help_of_inspect_does_not_name_a_base_flag() {
    let help = help_text("inspect");

    assert!(
        help.contains(
            "Without this flag, discovery reads only git-tracked files when a CI environment \
             is detected."
        ),
        "{help}"
    );
    assert!(!help.contains("--base"), "{help}");
}
