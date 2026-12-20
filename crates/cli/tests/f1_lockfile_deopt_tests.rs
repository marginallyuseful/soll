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

/// Initializes a git repo with two "packages", each with a committed
/// `index.ts` and `package.json`, plus a root-level `pnpm-lock.yaml`.
fn init_monorepo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    std::fs::create_dir_all(root.join("packages/foo")).unwrap();
    std::fs::create_dir_all(root.join("packages/bar")).unwrap();
    std::fs::write(
        root.join("packages/foo/index.ts"),
        "export const foo = 1;\n",
    )
    .unwrap();
    std::fs::write(
        root.join("packages/foo/package.json"),
        "{\"name\":\"foo\",\"dependencies\":{\"lodash\":\"4.17.20\"}}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("packages/bar/index.ts"),
        "export const bar = 1;\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    dir
}

/// Extracts the sorted list of affected file paths from a `soll affected`
/// JSON envelope.
fn affected_paths(envelope: &serde_json::Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| {
            f["path"]
                .as_str()
                .expect("path must be a string")
                .to_string()
        })
        .collect()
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

#[test]
fn f1_lockfile_deopt_package_json_edit_deopts_to_package_scope_non_empty() {
    let dir = init_monorepo();
    let root = dir.path();

    // Edit a resolution field in packages/foo/package.json, uncommitted.
    std::fs::write(
        root.join("packages/foo/package.json"),
        "{\"name\":\"foo\",\"dependencies\":{\"lodash\":\"4.17.20\"},\"main\":\"index.ts\"}\n",
    )
    .unwrap();

    let envelope = run_soll(
        root,
        &["affected", "--changed", "packages/foo/package.json"],
    );
    let paths = affected_paths(&envelope);

    assert!(
        !paths.is_empty(),
        "package.json resolution-field edit must never prune to an empty affected set"
    );
    assert!(
        paths.iter().any(|p| p == "packages/foo/index.ts"),
        "expected packages/foo/index.ts in the deopt-scoped affected set, got: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p == "packages/bar/index.ts"),
        "package-scoped deopt must not over-select an unrelated package, got: {paths:?}"
    );
}

#[test]
fn f1_lockfile_deopt_lockfile_with_no_base_deopts_to_workspace_scope() {
    let dir = init_monorepo();
    let root = dir.path();

    // A brand-new, never-committed lockfile: git has no base pre-image for
    // it at all (`git show HEAD:pnpm-lock.yaml` fails).
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();

    let envelope = run_soll(root, &["affected", "--changed", "pnpm-lock.yaml"]);
    let paths = affected_paths(&envelope);

    assert!(
        !paths.is_empty(),
        "a lockfile change with no base pre-image must never prune to an empty affected set"
    );
    assert!(
        paths.iter().any(|p| p == "packages/foo/index.ts"),
        "expected workspace-scoped deopt to cover packages/foo/index.ts, got: {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p == "packages/bar/index.ts"),
        "expected workspace-scoped deopt to cover packages/bar/index.ts, got: {paths:?}"
    );
}

#[test]
fn f1_lockfile_deopt_surfaces_deopt_record_in_json_envelope() {
    let dir = init_monorepo();
    let root = dir.path();

    std::fs::write(
        root.join("packages/foo/package.json"),
        "{\"name\":\"foo\",\"dependencies\":{\"lodash\":\"4.17.20\"},\"main\":\"index.ts\"}\n",
    )
    .unwrap();

    let envelope = run_soll(
        root,
        &["affected", "--changed", "packages/foo/package.json"],
    );
    let deopts = envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array");
    assert_eq!(
        deopts.len(),
        1,
        "expected exactly one deopt record, got: {deopts:?}"
    );
    assert_eq!(deopts[0]["path"], "packages/foo/package.json");
    assert_eq!(deopts[0]["scope"], "package:packages/foo");
    assert_eq!(deopts[0]["precise"], false);
}

#[test]
fn f1_lockfile_deopt_empty_deopts_array_for_precise_lockfile_diff() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();

    let envelope = run_soll(root, &["affected", "--changed", "pnpm-lock.yaml"]);
    let deopts = envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array");
    assert!(
        deopts.is_empty(),
        "a precisely-diffable lockfile change must not deopt, got: {deopts:?}"
    );
}

#[test]
fn f1_lockfile_deopt_config_can_disable_manifest_detection() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    std::fs::write(
        root.join("soll.toml"),
        "[affected]\nmanifest-deopt = false\n",
    )
    .unwrap();
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();

    let envelope = run_soll(root, &["affected", "--changed", "pnpm-lock.yaml"]);
    let changed_packages = envelope["data"]["changedPackages"]
        .as_array()
        .expect("changedPackages must be an array");
    assert!(
        changed_packages.is_empty(),
        "manifest-deopt = false must disable auto-detection entirely, got: {changed_packages:?}"
    );
    let deopts = envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array");
    assert!(
        deopts.is_empty(),
        "manifest-deopt = false must disable the deopt safety net too, got: {deopts:?}"
    );
}

#[test]
fn f1_lockfile_deopt_explicit_lockfile_flags_are_removed() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--changed",
            "pnpm-lock.yaml",
            "--lockfile-old",
            "a",
            "--lockfile-new",
            "b",
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");

    assert!(
        !output.status.success(),
        "--lockfile-old/--lockfile-new must no longer be recognised flags"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unexpected argument") || stderr.contains("lockfile-old"),
        "expected a clap 'unexpected argument' error, got: {stderr}"
    );
}

#[test]
fn f1_lockfile_deopt_detects_fully_committed_bump_with_clean_working_tree() {
    // Mirrors the red-CI replay pattern: the harness checks out the bumped
    // commit as HEAD with NO uncommitted diff and invokes `soll affected
    // --changed <lockfile>` with no --base flag at all. Diffing "HEAD vs
    // disk" degenerates to comparing identical content in this case; soll
    // must still detect the bump by walking back to HEAD's parent.
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "bump lodash"]);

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
        "expected the fully-committed bump to be detected via HEAD's parent, got: {names:?}"
    );
}

#[test]
fn f1_lockfile_deopt_base_flag_only_detects_committed_lockfile_bump() {
    // Bug 1: --base-only invocations (no --changed) must run manifest
    // resolution on the git-discovered changed files. Currently manifest
    // resolution only inspects args.changed, so it never fires.
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    // Tag the initial commit, then commit a lockfile bump.
    git(root, &["tag", "before-bump"]);
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "bump lodash"]);

    // Invoke with --base before-bump and NO --changed: the changed-file set
    // comes from snapshot.changed_files.
    let envelope = run_soll(root, &["affected", "--base", "before-bump"]);
    let changed_packages = envelope["data"]["changedPackages"]
        .as_array()
        .expect("changedPackages must be an array");
    let names: Vec<&str> = changed_packages
        .iter()
        .map(|v| v.as_str().expect("package name must be a string"))
        .collect();
    assert!(
        names.contains(&"lodash"),
        "--base-only invocation must detect the committed lockfile bump, got: {names:?}"
    );
}

#[test]
fn f1_lockfile_deopt_base_mode_package_json_edit_deopts_to_correct_package_scope() {
    let dir = init_monorepo();
    let root = dir.path();

    // Tag the initial commit for a stable base ref (use a different name
    // from the branch to avoid git ref ambiguity).
    git(root, &["tag", "baseline"]);

    // Edit a resolution field of packages/foo/package.json and commit it.
    std::fs::write(
        root.join("packages/foo/package.json"),
        "{\"name\":\"foo\",\"dependencies\":{\"lodash\":\"4.17.20\"},\"main\":\"index.ts\"}\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "edit foo package.json"]);

    // Invoke with --base baseline (NO --changed) so changed files come from git.
    let envelope = run_soll(root, &["affected", "--base", "baseline"]);
    let paths = affected_paths(&envelope);

    // Check deopt scope is root-relative (NOT absolute).
    let deopts = envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array");
    assert_eq!(
        deopts.len(),
        1,
        "expected exactly one deopt record, got: {deopts:?}"
    );
    let scope = deopts[0]["scope"].as_str().expect("scope must be a string");
    assert_eq!(
        scope, "package:packages/foo",
        "deopt scope must be root-relative, not absolute, got: {scope}"
    );

    // Verify the affected set is scoped to packages/foo (not empty, not over-selected).
    assert!(
        !paths.is_empty(),
        "package.json resolution-field edit must never prune to an empty affected set"
    );
    assert!(
        paths.iter().any(|p| p == "packages/foo/index.ts"),
        "expected packages/foo/index.ts in the deopt-scoped affected set, got: {paths:?}"
    );
    assert!(
        !paths.iter().any(|p| p == "packages/bar/index.ts"),
        "package-scoped deopt must not over-select an unrelated package, got: {paths:?}"
    );
}

#[test]
fn f1_lockfile_deopt_base_mode_new_lockfile_no_base_deopts_to_workspace() {
    let dir = init_monorepo();
    let root = dir.path();

    // Tag the initial commit for a stable base ref.
    git(root, &["tag", "baseline"]);

    // Add a brand-new root lockfile (no base pre-image) and commit it.
    std::fs::write(root.join("pnpm-lock.yaml"), pnpm_lock(NEW_LODASH)).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "add pnpm-lock.yaml"]);

    // Invoke with --base baseline (NO --changed) so changed files come from git.
    let envelope = run_soll(root, &["affected", "--base", "baseline"]);
    let paths = affected_paths(&envelope);

    // Check deopt scope is root-relative (NOT absolute) and covers workspace.
    let deopts = envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array");
    assert_eq!(
        deopts.len(),
        1,
        "expected exactly one deopt record, got: {deopts:?}"
    );
    let scope = deopts[0]["scope"].as_str().expect("scope must be a string");
    assert!(
        !scope.starts_with('/'),
        "deopt scope must be root-relative, not absolute, got: {scope}"
    );

    // Verify the affected set is non-empty and covers workspace files.
    assert!(
        !paths.is_empty(),
        "a lockfile change with no base pre-image must never prune to an empty affected set"
    );
    assert!(
        paths.iter().any(|p| p == "packages/foo/index.ts"),
        "expected workspace-scoped deopt to cover packages/foo/index.ts, got: {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p == "packages/bar/index.ts"),
        "expected workspace-scoped deopt to cover packages/bar/index.ts, got: {paths:?}"
    );
}
