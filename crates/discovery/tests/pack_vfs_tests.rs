use std::path::Path;
use std::process::Command;

use soll_core::vfs::Vfs;
use soll_discovery::pack_vfs::GitPackVfs;
use tempfile::TempDir;

/// Run a git command in the given directory, panicking on failure.
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .expect("git failed to start");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Create a git repo with two committed files for testing.
fn setup_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init"]);
    std::fs::write(dir.path().join("hello.ts"), "export const x = 1;\n").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.ts"),
        "import { x } from '../hello';\n",
    )
    .unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "initial"]);
    dir
}

#[test]
fn from_head_succeeds_for_git_repo() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path());
    assert!(vfs.is_some(), "from_head should return Some for a git repo");
}

#[test]
fn from_head_returns_none_for_non_repo() {
    let dir = TempDir::new().unwrap();
    assert!(
        GitPackVfs::from_head(dir.path()).is_none(),
        "from_head should return None for a non-git directory"
    );
}

#[test]
fn read_to_string_returns_committed_not_working_tree_content() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Overwrite the working tree file AFTER constructing the VFS.
    // The VFS should still return the committed content from the ODB,
    // not the modified working tree content.
    std::fs::write(dir.path().join("hello.ts"), "modified!\n").unwrap();

    let content = vfs.read_to_string(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(
        content, "export const x = 1;\n",
        "should read from git ODB, not working tree"
    );
}

#[test]
fn read_to_string_reads_nested_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let content = vfs.read_to_string(&dir.path().join("src/lib.ts")).unwrap();
    assert_eq!(content, "import { x } from '../hello';\n");
}

#[test]
fn read_returns_committed_bytes() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let bytes = vfs.read(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(bytes, b"export const x = 1;\n");
}

#[test]
fn falls_back_to_disk_for_untracked_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Create an untracked file (not in the git tree).
    std::fs::write(dir.path().join("untracked.ts"), "untracked\n").unwrap();

    let content = vfs
        .read_to_string(&dir.path().join("untracked.ts"))
        .unwrap();
    assert_eq!(
        content, "untracked\n",
        "should fall back to OsFs for untracked files"
    );
}

#[test]
fn returns_io_error_for_missing_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let result = vfs.read_to_string(&dir.path().join("does-not-exist.ts"));
    assert!(
        result.is_err(),
        "should return error for file that doesn't exist anywhere"
    );
}

#[test]
fn is_file_delegates_to_os() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(vfs.is_file(&dir.path().join("hello.ts")));
    assert!(!vfs.is_file(&dir.path().join("nonexistent.ts")));
}

#[test]
fn file_size_delegates_to_os() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let size = vfs.file_size(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(size, 20, "export const x = 1;\\n is 20 bytes");
}

#[test]
fn path_outside_root_falls_back() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // A path outside the repo root should fall through to OsFs.
    let result = vfs.read_to_string(Path::new("/tmp/definitely-not-here.ts"));
    assert!(result.is_err());
}
