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
///
/// Disables GPG/SSH signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn setup_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init", "-b", "main"]);
    git(dir.path(), &["config", "commit.gpgsign", "false"]);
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

// ── is_file optimisation ────────────────────────────────────────────

#[test]
fn is_file_true_for_tracked_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(vfs.is_file(&dir.path().join("hello.ts")));
    assert!(vfs.is_file(&dir.path().join("src/lib.ts")));
}

#[test]
fn is_file_true_for_tracked_even_after_working_tree_delete() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Delete the working tree file — is_file should still return true
    // because the blob exists in the OID map at HEAD.
    std::fs::remove_file(dir.path().join("hello.ts")).unwrap();
    assert!(
        vfs.is_file(&dir.path().join("hello.ts")),
        "tracked file should report is_file=true even when deleted from worktree"
    );
}

#[test]
fn is_file_true_for_untracked_file_via_fallback() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    std::fs::write(dir.path().join("new.ts"), "new").unwrap();
    assert!(
        vfs.is_file(&dir.path().join("new.ts")),
        "untracked file should be found via OsFs fallback"
    );
}

#[test]
fn is_file_false_for_nonexistent() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(!vfs.is_file(&dir.path().join("nonexistent.ts")));
}

// ── is_dir optimisation ─────────────────────────────────────────────

#[test]
fn is_dir_true_for_tracked_directory() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(
        vfs.is_dir(&dir.path().join("src")),
        "directory containing tracked files should be detected"
    );
}

#[test]
fn is_dir_true_even_after_working_tree_rmdir() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Remove the directory from the working tree.
    std::fs::remove_dir_all(dir.path().join("src")).unwrap();
    assert!(
        vfs.is_dir(&dir.path().join("src")),
        "tracked directory should report is_dir=true even when deleted from worktree"
    );
}

#[test]
fn is_dir_false_for_file_path() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(
        !vfs.is_dir(&dir.path().join("hello.ts")),
        "file path should not report as directory"
    );
}

#[test]
fn is_dir_falls_back_for_untracked_directory() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    std::fs::create_dir_all(dir.path().join("untracked_dir")).unwrap();
    assert!(
        vfs.is_dir(&dir.path().join("untracked_dir")),
        "untracked directory should be found via OsFs fallback"
    );
}

// ── file_size optimisation ──────────────────────────────────────────

#[test]
fn file_size_returns_correct_size_for_tracked_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let size = vfs.file_size(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(size, 20, "export const x = 1;\\n is 20 bytes");
}

#[test]
fn file_size_works_after_working_tree_modification() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Modify the working tree file — file_size should return the committed
    // size from the ODB, not the modified file's size.
    std::fs::write(dir.path().join("hello.ts"), "much longer content now\n").unwrap();

    let size = vfs.file_size(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(
        size, 20,
        "should return committed blob size, not working tree size"
    );
}

#[test]
fn file_size_falls_back_for_untracked_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    std::fs::write(dir.path().join("untracked.ts"), "abc").unwrap();
    let size = vfs.file_size(&dir.path().join("untracked.ts")).unwrap();
    assert_eq!(size, 3, "untracked file size via OsFs fallback");
}

#[test]
fn file_size_error_for_missing() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(vfs.file_size(&dir.path().join("nope.ts")).is_err());
}

#[test]
fn path_outside_root_falls_back() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // A path outside the repo root should fall through to OsFs.
    let result = vfs.read_to_string(Path::new("/tmp/definitely-not-here.ts"));
    assert!(result.is_err());
}

#[test]
fn paths_below_a_tracked_file_and_a_tracked_directory_are_not_files() {
    let dir = setup_repo();
    std::fs::remove_file(dir.path().join("hello.ts")).unwrap();
    std::fs::remove_dir_all(dir.path().join("src")).unwrap();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(!vfs.is_file(&dir.path().join("hello.ts/inner.ts")));
    assert!(!vfs.is_file(&dir.path().join("src")));
    assert!(vfs.is_dir(&dir.path().join("src")));
    assert!(vfs.is_file(&dir.path().join("src/lib.ts")));
}

#[cfg(unix)]
#[test]
fn a_tracked_symlink_reads_the_content_of_its_target_not_the_link_text() {
    let dir = setup_repo();
    std::os::unix::fs::symlink("hello.ts", dir.path().join("link.ts")).unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "link"]);
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();
    let link = dir.path().join("link.ts");
    assert_eq!(vfs.read_to_string(&link).unwrap(), "export const x = 1;\n");
    assert_eq!(vfs.read(&link).unwrap(), b"export const x = 1;\n");
    assert_eq!(vfs.file_size(&link).unwrap(), 20);
}
