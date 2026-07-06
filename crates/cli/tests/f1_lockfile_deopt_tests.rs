//! End-to-end tests for F-1: `soll affected` must never silently prune a
//! dependency-manifest-only change to an empty set.
//!
//! These tests spawn the real compiled `soll` binary against a temporary git
//! repository, exercising the exact CLI wiring in `main.rs`
//! (`resolve_changed_packages` -> `run_affected`) rather than reimplementing
//! it. See `docs/briefs/f1-lockfile-deopt.md`.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

/// Initializes a git repo with one committed source file and a committed
/// `pnpm-lock.yaml` pinning `lodash@4.17.20`.
fn init_repo_with_lockfile() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    std::fs::write(root.join("index.ts"), "export const x = 1;\n").unwrap();
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(OLD_LODASH)).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    dir
}

const OLD_LODASH: &str = "4.17.20";
const NEW_LODASH: &str = "4.17.21";

fn pnpm_lock(lodash_version: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  lodash@{lodash_version}:\n    resolution: {{integrity: sha512-v{lodash_version}==}}\n"
    )
}

/// Run a git command in the given directory, panicking on failure.
fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        status.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&status.stderr)
    );
}

/// Runs the compiled `soll` binary with the given args in `root`, returning
/// the parsed JSON envelope from stdout.
fn run_soll(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

#[test]
fn f1_lockfile_deopt_auto_detects_lockfile_change_without_flag() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    // Bump lodash in the working tree, uncommitted — no --lockfile-* flag.
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();

    let envelope = run_soll(root, &["affected", "--changed", "pnpm-lock.yaml"]);
    let changed_packages = envelope["data"]["changedPackages"]
        .as_array()
        .expect("changedPackages must be an array");
    let names: Vec<&str> = changed_packages
        .iter()
        .map(|v| v.as_str().expect("package name must be a string"))
        .collect();
    assert!(
        names.contains(&"lodash"),
        "expected auto-detected lockfile diff to report 'lodash' changed, got: {names:?}"
    );
}
