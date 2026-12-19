//! End-to-end tests for `--no-cache` on `soll affected` and `soll inspect`.
//!
//! Each test spawns the real `soll` binary on a temporary git repository.
//! An untracked file is edited after a warm run. The git-aware cache cannot
//! see that edit, because it validates against the git index only.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const UNTRACKED_BEFORE: &str = "import { b } from \"./b\";\nexport const u = b;\n";
const UNTRACKED_AFTER: &str = "import { c } from \"./c\";\nexport const u = c;\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn fixture_with_untracked_file() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::write(root.join("b.ts"), "export const b = 1;\n").unwrap();
    std::fs::write(root.join("c.ts"), "export const c = 2;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    std::fs::write(root.join("u.ts"), UNTRACKED_BEFORE).unwrap();
    dir
}

fn soll_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(args).current_dir(root);
    command
}

fn run_soll(root: &Path, args: &[&str]) -> Value {
    envelope(soll_command(root, args))
}

fn run_soll_outside_ci(root: &Path, args: &[&str]) -> Value {
    let mut command = soll_command(root, args);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    envelope(command)
}

fn envelope(mut command: Command) -> Value {
    let output = command.output().expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn affected_paths(envelope: &Value) -> Vec<String> {
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("no data.files in {envelope}"))
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_owned())
        .collect();
    paths.sort();
    paths
}

fn inspect_edges(envelope: &Value) -> Vec<(String, String)> {
    let mut edges: Vec<(String, String)> = envelope["data"]["edges"]
        .as_array()
        .unwrap_or_else(|| panic!("no data.edges in {envelope}"))
        .iter()
        .map(|e| {
            (
                e["from"].as_str().unwrap().to_owned(),
                e["to"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    edges.sort();
    edges
}

const AFFECTED_ARGS: [&str; 4] = ["affected", "--changed", "c.ts", "--include-untracked"];

#[test]
#[ignore = "records a known stale result: the warm cache does not see an edit of an untracked file; delete this test when the cache checks untracked files"]
fn affected_default_run_serves_stale_graph_after_untracked_edit() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    let warm = run_soll(root, &AFFECTED_ARGS);
    assert_eq!(affected_paths(&warm), vec!["c.ts"]);

    std::fs::write(root.join("u.ts"), UNTRACKED_AFTER).unwrap();

    let cached = run_soll(root, &AFFECTED_ARGS);
    assert_eq!(
        affected_paths(&cached),
        vec!["c.ts"],
        "premise: the warm cache hides the untracked edit"
    );
}

#[test]
fn affected_no_cache_computes_from_working_tree() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    let warm = run_soll(root, &AFFECTED_ARGS);
    assert_eq!(affected_paths(&warm), vec!["c.ts"]);

    std::fs::write(root.join("u.ts"), UNTRACKED_AFTER).unwrap();

    let mut args = AFFECTED_ARGS.to_vec();
    args.push("--no-cache");
    let fresh = run_soll(root, &args);
    assert_eq!(affected_paths(&fresh), vec!["c.ts", "u.ts"]);
}

#[test]
#[ignore = "records a known stale result: the warm cache does not see an edit of an untracked file; delete this test when the cache checks untracked files"]
fn inspect_default_run_serves_stale_graph_after_untracked_edit() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    let warm = run_soll_outside_ci(root, &["inspect", "u.ts"]);
    assert_eq!(
        inspect_edges(&warm),
        vec![("u.ts".to_owned(), "b.ts".to_owned())]
    );

    std::fs::write(root.join("u.ts"), UNTRACKED_AFTER).unwrap();

    let cached = run_soll_outside_ci(root, &["inspect", "u.ts"]);
    assert_eq!(
        inspect_edges(&cached),
        vec![("u.ts".to_owned(), "b.ts".to_owned())],
        "premise: the warm cache hides the untracked edit"
    );
}

#[test]
fn inspect_no_cache_computes_from_working_tree() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    let warm = run_soll_outside_ci(root, &["inspect", "u.ts"]);
    assert_eq!(
        inspect_edges(&warm),
        vec![("u.ts".to_owned(), "b.ts".to_owned())]
    );

    std::fs::write(root.join("u.ts"), UNTRACKED_AFTER).unwrap();

    let fresh = run_soll_outside_ci(root, &["inspect", "u.ts", "--no-cache"]);
    assert_eq!(
        inspect_edges(&fresh),
        vec![("u.ts".to_owned(), "c.ts".to_owned())]
    );
}

#[test]
fn affected_no_cache_does_not_create_cache_directory() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    let mut args = AFFECTED_ARGS.to_vec();
    args.push("--no-cache");
    run_soll(root, &args);

    assert!(
        !root.join(".git/soll").exists(),
        "--no-cache must not write the cache"
    );
}

#[test]
fn inspect_no_cache_does_not_create_cache_directory() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();

    run_soll_outside_ci(root, &["inspect", "u.ts", "--no-cache"]);

    assert!(
        !root.join(".git/soll").exists(),
        "--no-cache must not write the cache"
    );
}

#[test]
fn inspect_no_cache_reads_uncommitted_edit_of_tracked_file() {
    let repo = fixture_with_untracked_file();
    let root = repo.path();
    std::fs::write(root.join("t.ts"), UNTRACKED_BEFORE).unwrap();
    git(root, &["add", "t.ts"]);
    git(root, &["commit", "-m", "add t"]);
    std::fs::write(root.join("t.ts"), UNTRACKED_AFTER).unwrap();

    let fresh = run_soll(root, &["inspect", "t.ts", "--no-cache"]);
    assert_eq!(
        inspect_edges(&fresh),
        vec![("t.ts".to_owned(), "c.ts".to_owned())]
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
fn no_cache_help_names_each_cache_that_the_flag_turns_off() {
    for command in ["affected", "inspect"] {
        let help = help_text(command);

        assert!(
            help.contains(
                "Disable each on-disk cache: the facts cache, the manifest with its graph and \
                 resolution caches, the OID snapshot and the git pack reader."
            ),
            "{command}: {help}"
        );
        assert!(
            help.contains("Each run with this flag is a cold run."),
            "{command}: {help}"
        );
    }
}

#[test]
fn no_cache_help_of_check_and_config_names_the_caches_without_a_pack_reader() {
    for command in ["check", "config"] {
        let help = help_text(command);

        assert!(
            help.contains(
                "Disable each on-disk cache: the facts cache, the manifest with its graph and \
                 resolution caches, and the OID snapshot."
            ),
            "{command}: {help}"
        );
    }
}
