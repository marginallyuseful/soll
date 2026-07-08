//! Tests for `GitSourceDiscovery::read_file_at_rev` — reading a file's
//! content at an arbitrary git revision (used for manifest/lockfile diffing
//! in both the CLI and napi paths, see docs/briefs/f1-lockfile-deopt.md).

use std::fs;
use std::process::Command;

use soll_discovery::GitSourceDiscovery;
use tempfile::TempDir;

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

fn init_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    dir
}

#[test]
fn read_file_at_rev_returns_content_at_head() {
    let dir = init_repo();
    let root = dir.path();
    fs::write(root.join("a.txt"), "hello").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD", "a.txt");
    assert_eq!(content, Some("hello".to_string()));
}

#[test]
fn read_file_at_rev_supports_tilde_ancestor_suffix() {
    let dir = init_repo();
    let root = dir.path();
    fs::write(root.join("a.txt"), "first").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c1"]);

    fs::write(root.join("a.txt"), "second").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c2"]);

    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD~1", "a.txt");
    assert_eq!(content, Some("first".to_string()));
}

#[test]
fn read_file_at_rev_returns_none_for_missing_path() {
    let dir = init_repo();
    let root = dir.path();
    fs::write(root.join("a.txt"), "hello").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD", "missing.txt");
    assert_eq!(content, None);
}

#[test]
fn read_file_at_rev_tilde_beyond_history_returns_none() {
    let dir = init_repo();
    let root = dir.path();
    fs::write(root.join("a.txt"), "first").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c1"]);

    fs::write(root.join("a.txt"), "second").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c2"]);

    // Only 2 commits exist, so HEAD~5 should return None.
    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD~5", "a.txt");
    assert_eq!(content, None);
}

#[test]
fn read_file_at_rev_tilde_within_history_resolves_correct_ancestor() {
    let dir = init_repo();
    let root = dir.path();
    fs::write(root.join("a.txt"), "first").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c1"]);

    fs::write(root.join("a.txt"), "second").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c2"]);

    fs::write(root.join("a.txt"), "third").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "c3"]);

    // HEAD~0 should be HEAD itself.
    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD~0", "a.txt");
    assert_eq!(content, Some("third".to_string()));

    // HEAD~1 should be the second commit.
    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD~1", "a.txt");
    assert_eq!(content, Some("second".to_string()));

    // HEAD~2 should be the first commit.
    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD~2", "a.txt");
    assert_eq!(content, Some("first".to_string()));

    // HEAD without tilde should also work.
    let content = GitSourceDiscovery::read_file_at_rev(root, "HEAD", "a.txt");
    assert_eq!(content, Some("third".to_string()));
}
