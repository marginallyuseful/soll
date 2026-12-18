//! Tests for changed-file detection in [`GitSourceDiscovery`].
//!
//! These tests verify that `SourceSnapshot::changed_files` is populated
//! correctly when `DiscoveryOptions::base_ref` is provided, that paths
//! are absolute, that extension/exclude filters apply to changed files,
//! and that invalid refs produce `DiscoveryError::InvalidBaseRef`.

use std::fs;
use std::process::Command;

use soll_discovery::{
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

fn commit_file(root: &std::path::Path, name: &str) -> String {
    fs::write(root.join(name), name).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", name]);
    head_sha(root)
}

fn changed_names(root: &std::path::Path, base_ref: &str) -> Result<Vec<String>, DiscoveryError> {
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        base_ref: Some(base_ref.to_string()),
        ..Default::default()
    };
    let snapshot = disco.discover(root, &options)?;
    let mut names: Vec<String> = snapshot
        .changed_files
        .unwrap()
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    Ok(names)
}

fn linear_repo() -> (TempDir, Vec<String>) {
    let dir = setup_repo(&[("a.ts", "")]);
    let root = dir.path();
    let first = head_sha(root);
    let shas = vec![
        first,
        commit_file(root, "b.ts"),
        commit_file(root, "c.ts"),
        commit_file(root, "d.ts"),
    ];
    (dir, shas)
}

#[test]
fn base_ref_full_sha_with_caret_resolves_to_first_parent() {
    let (dir, shas) = linear_repo();
    let base = format!("{}^", shas[3]);
    assert_eq!(changed_names(dir.path(), &base).unwrap(), vec!["d.ts"]);
}

#[test]
fn base_ref_abbreviated_sha_with_caret_resolves() {
    let (dir, shas) = linear_repo();
    let base = format!("{}^", &shas[3][..8]);
    assert_eq!(changed_names(dir.path(), &base).unwrap(), vec!["d.ts"]);
}

#[test]
fn base_ref_abbreviated_sha_resolves() {
    let (dir, shas) = linear_repo();
    assert_eq!(
        changed_names(dir.path(), &shas[2][..8]).unwrap(),
        vec!["d.ts"]
    );
}

#[test]
fn base_ref_head_tilde_n_resolves() {
    let (dir, _) = linear_repo();
    assert_eq!(
        changed_names(dir.path(), "HEAD~2").unwrap(),
        vec!["c.ts", "d.ts"]
    );
}

#[test]
fn base_ref_chain_of_suffixes_resolves() {
    let (dir, _) = linear_repo();
    assert_eq!(
        changed_names(dir.path(), "HEAD~2^").unwrap(),
        vec!["b.ts", "c.ts", "d.ts"]
    );
    assert_eq!(
        changed_names(dir.path(), "HEAD^^").unwrap(),
        vec!["c.ts", "d.ts"]
    );
    assert_eq!(
        changed_names(dir.path(), "HEAD~1~1").unwrap(),
        vec!["c.ts", "d.ts"]
    );
}

#[test]
fn base_ref_branch_name_with_tilde_resolves() {
    let (dir, _) = linear_repo();
    let branch = String::from_utf8(git(dir.path(), &["branch", "--show-current"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    assert_eq!(
        changed_names(dir.path(), &format!("{branch}~1")).unwrap(),
        vec!["d.ts"]
    );
}

fn merge_repo() -> (TempDir, String) {
    let dir = setup_repo(&[("a.ts", "")]);
    let root = dir.path();
    let trunk = String::from_utf8(git(root, &["branch", "--show-current"]).stdout)
        .unwrap()
        .trim()
        .to_string();
    git(root, &["checkout", "-b", "feature"]);
    commit_file(root, "b.ts");
    git(root, &["checkout", &trunk]);
    commit_file(root, "c.ts");
    git(root, &["merge", "--no-ff", "feature", "-m", "merge"]);
    let merge = head_sha(root);
    (dir, merge)
}

#[test]
fn base_ref_second_parent_of_merge_resolves() {
    let (dir, merge) = merge_repo();
    assert_eq!(
        changed_names(dir.path(), &format!("{merge}^2")).unwrap(),
        vec!["c.ts"]
    );
    assert_eq!(
        changed_names(dir.path(), &format!("{merge}^1")).unwrap(),
        vec!["b.ts"]
    );
    assert_eq!(
        changed_names(dir.path(), &format!("{merge}^")).unwrap(),
        vec!["b.ts"]
    );
}

#[test]
fn base_ref_chain_through_second_parent_resolves() {
    let (dir, _) = merge_repo();
    assert_eq!(
        changed_names(dir.path(), "HEAD^2^").unwrap(),
        vec!["b.ts", "c.ts"]
    );
}

fn reason_of(root: &std::path::Path, base_ref: &str) -> String {
    match changed_names(root, base_ref) {
        Err(DiscoveryError::InvalidBaseRef { reason, .. }) => reason,
        other => panic!("expected InvalidBaseRef for {base_ref}, got {other:?}"),
    }
}

#[test]
fn base_ref_tilde_past_root_names_the_suffix() {
    let (dir, _) = linear_repo();
    assert!(reason_of(dir.path(), "HEAD~9").contains("'~9'"));
}

#[test]
fn base_ref_missing_second_parent_names_the_suffix() {
    let (dir, _) = linear_repo();
    assert!(reason_of(dir.path(), "HEAD^2").contains("'^2'"));
}

#[test]
fn base_ref_malformed_suffix_names_the_suffix() {
    let (dir, _) = linear_repo();
    assert!(reason_of(dir.path(), "HEAD^x").contains("'^x'"));
    assert!(reason_of(dir.path(), "HEAD~x").contains("'~x'"));
}

#[test]
fn base_ref_unknown_base_with_suffix_names_the_base() {
    let (dir, _) = linear_repo();
    assert!(reason_of(dir.path(), "nope~1").contains("cannot resolve 'nope'"));
}

#[test]
fn base_ref_unknown_abbreviation_is_rejected() {
    let (dir, _) = linear_repo();
    assert!(reason_of(dir.path(), "abc").contains("cannot resolve 'abc'"));
}
