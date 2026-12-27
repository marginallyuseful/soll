use std::fs;
use std::path::Path;
use std::process::Command;

use soll_discovery::RevisionTree;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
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
    assert!(output.status.success(), "git {args:?}");
}

fn repository_with_a_deleted_file() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "--quiet"]);
    fs::create_dir_all(root.join("src/deep")).unwrap();
    fs::write(root.join("src/deep/gone.ts"), "export const gone = 1;\n").unwrap();
    fs::write(root.join("src/kept.ts"), "export const kept = 1;\n").unwrap();
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "first"]);
    git(root, &["rm", "--quiet", "src/deep/gone.ts"]);
    git(root, &["commit", "--quiet", "-m", "second"]);
    dir
}

#[test]
fn a_file_of_an_older_revision_reads_its_content() {
    let dir = repository_with_a_deleted_file();
    let tree = RevisionTree::open(dir.path(), "HEAD~1").unwrap();
    assert_eq!(
        tree.blob("src/deep/gone.ts").unwrap(),
        b"export const gone = 1;\n"
    );
}

#[test]
fn a_file_that_the_revision_lacks_has_no_content() {
    let dir = repository_with_a_deleted_file();
    let tree = RevisionTree::open(dir.path(), "HEAD").unwrap();
    assert!(tree.blob("src/deep/gone.ts").is_none());
    assert!(tree.blob("src/missing/gone.ts").is_none());
    assert_eq!(
        tree.blob("src/kept.ts").unwrap(),
        b"export const kept = 1;\n"
    );
}

#[test]
fn a_directory_has_no_content() {
    let dir = repository_with_a_deleted_file();
    let tree = RevisionTree::open(dir.path(), "HEAD").unwrap();
    assert!(tree.blob("src").is_none());
    assert!(tree.blob("src/kept.ts/inside").is_none());
}

#[test]
fn an_unknown_revision_does_not_open() {
    let dir = repository_with_a_deleted_file();
    assert!(RevisionTree::open(dir.path(), "no-such-revision").is_none());
}

#[test]
fn has_file_tells_a_file_from_a_directory_and_a_missing_path() {
    let dir = repository_with_a_deleted_file();
    let older = RevisionTree::open(dir.path(), "HEAD~1").unwrap();
    let newer = RevisionTree::open(dir.path(), "HEAD").unwrap();
    assert!(older.has_file("src/deep/gone.ts"));
    assert!(!newer.has_file("src/deep/gone.ts"));
    assert!(newer.has_file("src/kept.ts"));
    assert!(!newer.has_file("src"));
    assert!(!newer.has_file("src/kept.ts/inside"));
}

#[test]
fn a_second_read_of_the_same_path_gives_the_same_content() {
    let dir = repository_with_a_deleted_file();
    let tree = RevisionTree::open(dir.path(), "HEAD~1").unwrap();
    let first = tree.blob("src/deep/gone.ts");
    assert_eq!(first, tree.blob("src/deep/gone.ts"));
    assert!(first.is_some());
}
