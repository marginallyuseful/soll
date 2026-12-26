use std::path::{Path, PathBuf};
use std::process::Command;

use soll_discovery::GitSourceDiscovery;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "protocol.file.allow=always"])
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
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("directories");
    std::fs::write(path, content).expect("a file");
}

fn scratch() -> TempDir {
    TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory")
}

fn repository(root: &Path) {
    git(root, &["init", "--quiet", "--initial-branch=main"]);
    write(root, "test/v.test.ts", "import {x} from '../vendor/x';\n");
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "base"]);
}

fn changed(root: &Path) -> Vec<PathBuf> {
    GitSourceDiscovery::compute_all_changes(root, Some("main")).expect("changed files")
}

fn assert_has(root: &Path, relative: &str) {
    let files = changed(root);
    assert!(
        files.contains(&root.join(relative)),
        "{relative} is missing from {files:?}"
    );
}

#[test]
fn an_edit_in_a_nested_repository_is_in_the_changed_set() {
    let dir = scratch();
    let root = dir.path();
    repository(root);
    std::fs::create_dir(root.join("vendor")).expect("directory");
    git(&root.join("vendor"), &["init", "--quiet"]);
    write(root, "vendor/x.ts", "export const x = 1;\n");
    git(&root.join("vendor"), &["add", "--all"]);
    git(&root.join("vendor"), &["commit", "--quiet", "-m", "inner"]);
    write(root, "vendor/x.ts", "export const x = 2;\n");
    assert_has(root, "vendor/x.ts");
}

#[test]
fn an_edit_in_a_submodule_is_in_the_changed_set() {
    let dir = scratch();
    let root = dir.path();
    let inner = scratch();
    git(inner.path(), &["init", "--quiet", "--initial-branch=main"]);
    write(inner.path(), "x.ts", "export const x = 1;\n");
    git(inner.path(), &["add", "--all"]);
    git(inner.path(), &["commit", "--quiet", "-m", "inner"]);
    repository(root);
    let url = inner.path().to_str().expect("a path");
    git(root, &["submodule", "--quiet", "add", url, "vendor"]);
    git(root, &["commit", "--quiet", "-m", "submodule"]);
    write(root, "vendor/x.ts", "export const x = 2;\n");
    assert_has(root, "vendor/x.ts");
}

#[test]
fn an_edit_in_a_linked_worktree_is_in_the_changed_set() {
    let dir = scratch();
    let root = dir.path();
    repository(root);
    git(
        root,
        &["worktree", "add", "--quiet", "-b", "side", "vendor"],
    );
    write(root, "vendor/x.ts", "export const x = 2;\n");
    assert_has(root, "vendor/x.ts");
}
