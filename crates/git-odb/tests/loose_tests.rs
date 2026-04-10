/// Integration tests for loose object reading.
///
/// Creates real git repos via `git init` + `git hash-object` in temporary
/// directories, then reads the objects back through the loose reader.
use filescope_git_odb::{GitOdb, ObjectKind};
use std::process::Command;
use tempfile::TempDir;

/// Helper: create a temp git repo and return (dir, odb).
///
/// Disables GPG/SSH commit signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn make_repo() -> (TempDir, GitOdb) {
    let dir = TempDir::new().unwrap();
    Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    // Set required user config for commits.
    Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "commit.gpgsign", "false"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let odb = GitOdb::open(dir.path()).unwrap();
    (dir, odb)
}

#[test]
fn read_loose_blob() {
    let (dir, odb) = make_repo();

    // Write a blob via git hash-object.
    let output = Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"hello loose world")
                .unwrap();
            child.wait_with_output()
        })
        .unwrap();

    let hex_oid = String::from_utf8(output.stdout).unwrap().trim().to_string();
    let oid = filescope_git_odb::hex_to_bytes(&hex_oid).unwrap();

    let obj = odb.read_object(&oid).unwrap();
    assert_eq!(obj.kind, ObjectKind::Blob);
    assert_eq!(obj.data, b"hello loose world");
}

#[test]
fn read_loose_commit() {
    let (dir, odb) = make_repo();

    // Create a file and commit.
    std::fs::write(dir.path().join("file.txt"), "content").unwrap();
    Command::new("git")
        .args(["add", "file.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "initial"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let hex_oid = String::from_utf8(output.stdout).unwrap().trim().to_string();
    let oid = filescope_git_odb::hex_to_bytes(&hex_oid).unwrap();

    let obj = odb.read_object(&oid).unwrap();
    assert_eq!(obj.kind, ObjectKind::Commit);

    // The commit data should contain "tree " and "initial".
    let text = String::from_utf8_lossy(&obj.data);
    assert!(text.contains("tree "));
    assert!(text.contains("initial"));
}
