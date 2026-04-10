/// Integration tests for pack file reading with delta resolution.
///
/// Creates repos with multiple commits, forces a repack to move objects
/// into pack files, then reads them back through the pack reader.
/// Verifies against `git cat-file` output.
use filescope_git_odb::{GitOdb, ObjectKind};
use std::process::Command;
use tempfile::TempDir;

/// Helper: create a temp git repo with user config.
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

/// Helper: get the OID of HEAD via git rev-parse.
fn rev_parse(dir: &std::path::Path, rev: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", rev])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// Helper: get object content via git cat-file.
fn cat_file(dir: &std::path::Path, oid: &str) -> Vec<u8> {
    let output = Command::new("git")
        .args(["cat-file", "-p", oid])
        .current_dir(dir)
        .output()
        .unwrap();
    output.stdout
}

/// Helper: get object type via git cat-file.
fn cat_file_type(dir: &std::path::Path, oid: &str) -> String {
    let output = Command::new("git")
        .args(["cat-file", "-t", oid])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn read_commit_from_pack() {
    let (dir, _) = make_repo();

    // Create two commits to produce deltas when repacking.
    std::fs::write(dir.path().join("file.txt"), "version 1").unwrap();
    Command::new("git")
        .args(["add", "file.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "first"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    std::fs::write(dir.path().join("file.txt"), "version 2").unwrap();
    Command::new("git")
        .args(["add", "file.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "second"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let head_hex = rev_parse(dir.path(), "HEAD");

    // Repack and prune loose objects.
    Command::new("git")
        .args(["repack", "-a", "-d"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["prune-packed"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Re-open ODB after repack.
    let odb = GitOdb::open(dir.path()).unwrap();
    let oid = filescope_git_odb::hex_to_bytes(&head_hex).unwrap();

    let obj = odb.read_object(&oid).unwrap();
    assert_eq!(obj.kind, ObjectKind::Commit);

    // Verify against git cat-file.
    let expected_type = cat_file_type(dir.path(), &head_hex);
    assert_eq!(expected_type, "commit");

    let text = String::from_utf8_lossy(&obj.data);
    assert!(text.contains("second"));
}

#[test]
fn read_blob_from_pack() {
    let (dir, _) = make_repo();
    let content = "packed blob content here";

    std::fs::write(dir.path().join("blob.txt"), content).unwrap();
    Command::new("git")
        .args(["add", "blob.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "add blob"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Get the blob OID.
    let output = Command::new("git")
        .args(["rev-parse", "HEAD:blob.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let blob_hex = String::from_utf8(output.stdout).unwrap().trim().to_string();

    // Repack and prune.
    Command::new("git")
        .args(["repack", "-a", "-d"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["prune-packed"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let odb = GitOdb::open(dir.path()).unwrap();
    let oid = filescope_git_odb::hex_to_bytes(&blob_hex).unwrap();

    let obj = odb.read_object(&oid).unwrap();
    assert_eq!(obj.kind, ObjectKind::Blob);
    assert_eq!(String::from_utf8_lossy(&obj.data), content);
}

#[test]
fn read_delta_object_from_pack() {
    let (dir, _) = make_repo();

    // Create a large-ish file so git is likely to produce deltas.
    let base_content: String = (0..200)
        .map(|i| format!("line {i}: some content here\n"))
        .collect();
    std::fs::write(dir.path().join("big.txt"), &base_content).unwrap();
    Command::new("git")
        .args(["add", "big.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "big file v1"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    // Slightly modify the file to produce a delta.
    let mut modified = base_content.clone();
    modified.push_str("extra line at the end\n");
    std::fs::write(dir.path().join("big.txt"), &modified).unwrap();
    Command::new("git")
        .args(["add", "big.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "big file v2"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let blob_hex = {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD:big.txt"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };

    // Repack.
    Command::new("git")
        .args(["repack", "-a", "-d"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    Command::new("git")
        .args(["prune-packed"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let odb = GitOdb::open(dir.path()).unwrap();
    let oid = filescope_git_odb::hex_to_bytes(&blob_hex).unwrap();

    let obj = odb.read_object(&oid).unwrap();
    assert_eq!(obj.kind, ObjectKind::Blob);

    // Compare against git cat-file.
    let expected = cat_file(dir.path(), &blob_hex);
    assert_eq!(obj.data, expected);
}
