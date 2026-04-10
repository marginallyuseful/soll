//! Tests for changed-file detection in [`GitSourceDiscovery`].
//!
//! These tests verify that `SourceSnapshot::changed_files` is populated
//! correctly when `DiscoveryOptions::base_ref` is provided, that paths
//! are absolute, that extension/exclude filters apply to changed files,
//! and that invalid refs produce `DiscoveryError::InvalidBaseRef`.

use std::fs;
use std::process::Command;

use filescope_discovery::{
    DiscoveryError, DiscoveryMode, DiscoveryOptions, GitSourceDiscovery, SourceDiscovery,
};
use tempfile::TempDir;

/// Create a temporary git repo with an initial commit containing the given files.
///
/// Disables GPG/SSH commit signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn setup_repo(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .expect("failed to execute git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        output
    };

    git(&["init"]);
    git(&["config", "user.email", "test@test.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "commit.gpgsign", "false"]);

    for (path, content) in files {
        let file_path = root.join(path);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&file_path, content).unwrap();
    }

    git(&["add", "."]);
    git(&["commit", "-m", "initial"]);

    dir
}

/// Run a git command in the given directory, asserting success.
///
/// Panics with the stderr output if the command fails. This ensures that
/// issues like signing failures are caught immediately.
fn git(root: &std::path::Path, args: &[&str]) -> std::process::Output {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("failed to execute git");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Helper: get the current HEAD commit hash.
///
/// Asserts that `git rev-parse HEAD` succeeds so that a missing commit
/// is caught immediately rather than producing a misleading ref string.
fn head_sha(root: &std::path::Path) -> String {
    let output = git(root, &["rev-parse", "HEAD"]);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn changed_files_populated_with_base_ref() {
    let dir = setup_repo(&[("a.ts", "original")]);
    let root = dir.path();
    let base_ref = head_sha(root);

    // Add a new file and commit
    fs::write(root.join("b.ts"), "new file").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "second"]);

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref),
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options).unwrap();

    let changed = snapshot.changed_files.expect("should have changed files");
    assert_eq!(changed.len(), 1);
    assert!(changed[0].ends_with("b.ts"));
}

#[test]
fn changed_files_none_without_base_ref() {
    let dir = setup_repo(&[("a.ts", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert!(snapshot.changed_files.is_none());
}

#[test]
fn changed_files_are_absolute() {
    let dir = setup_repo(&[("a.ts", "original")]);
    let root = dir.path();
    let base_ref = head_sha(root);

    fs::write(root.join("b.ts"), "").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "second"]);

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref),
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options).unwrap();
    for path in snapshot.changed_files.unwrap() {
        assert!(path.is_absolute(), "path should be absolute: {path:?}");
    }
}

#[test]
fn changed_files_filtered_by_extension() {
    let dir = setup_repo(&[("a.ts", "")]);
    let root = dir.path();
    let base_ref = head_sha(root);

    fs::write(root.join("b.ts"), "").unwrap();
    fs::write(root.join("c.rs"), "").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "second"]);

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref),
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options).unwrap();
    let changed = snapshot.changed_files.unwrap();
    assert_eq!(changed.len(), 1);
    assert!(changed[0].ends_with("b.ts"));
}

#[test]
fn invalid_base_ref_returns_error() {
    let dir = setup_repo(&[("a.ts", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some("nonexistent-ref-xyz".into()),
        ..Default::default()
    };
    let result = disco.discover(dir.path(), &options);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(matches!(err, DiscoveryError::InvalidBaseRef { .. }));
}

#[test]
fn changed_files_includes_modified_existing_file() {
    let dir = setup_repo(&[("a.ts", "original content")]);
    let root = dir.path();
    let base_ref = head_sha(root);

    // Modify existing file and commit
    fs::write(root.join("a.ts"), "modified content").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "modify a.ts"]);

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref),
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options).unwrap();
    let changed = snapshot.changed_files.unwrap();
    assert_eq!(changed.len(), 1);
    assert!(changed[0].ends_with("a.ts"));
}

#[test]
fn changed_files_filtered_by_excludes() {
    let dir = setup_repo(&[("a.ts", "")]);
    let root = dir.path();
    let base_ref = head_sha(root);

    fs::create_dir_all(root.join("vendor")).unwrap();
    fs::write(root.join("b.ts"), "").unwrap();
    fs::write(root.join("vendor/c.ts"), "").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "second"]);

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref),
        exclude: vec!["vendor".into()],
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options).unwrap();
    let changed = snapshot.changed_files.unwrap();
    assert_eq!(changed.len(), 1);
    assert!(changed[0].ends_with("b.ts"));
}
