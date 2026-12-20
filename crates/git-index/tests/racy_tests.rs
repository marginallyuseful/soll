use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use soll_git_index::blob_oid::blob_oid;
use soll_git_index::{scan_working_tree, CacheValidator, GitIndex, IndexEntry, IndexStat};

const EMPTY_BLOB: &str = "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391";

fn hex(oid: &[u8; 20]) -> String {
    oid.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn git_hash_object(content: &[u8]) -> String {
    let mut child = Command::new("git")
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(content).unwrap();
    let output = child.wait_with_output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn seconds(sec: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(sec)
}

fn set_modified(path: &std::path::Path, time: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn tracked_file(
    dir: &std::path::Path,
    content: &[u8],
    recorded: &[u8],
    mtime_sec: u64,
) -> GitIndex {
    std::fs::write(dir.join("a.rs"), content).unwrap();
    set_modified(&dir.join("a.rs"), seconds(mtime_sec));
    GitIndex::from_entries(vec![IndexEntry {
        path: bstr::BString::from("a.rs"),
        oid: blob_oid(recorded),
        stat: IndexStat {
            mtime_sec: mtime_sec as u32,
            mtime_nsec: 0,
            size: recorded.len() as u32,
        },
    }])
}

#[test]
fn the_blob_oid_of_empty_content_is_the_git_oid() {
    assert_eq!(hex(&blob_oid(b"")), EMPTY_BLOB);
}

#[test]
fn the_blob_oid_equals_git_hash_object_at_every_block_boundary() {
    for length in [1usize, 54, 55, 56, 57, 63, 64, 65, 119, 120, 121, 128, 1000] {
        let content: Vec<u8> = (0..length).map(|i| (i * 7 % 251) as u8).collect();
        assert_eq!(
            hex(&blob_oid(&content)),
            git_hash_object(&content),
            "length {length}"
        );
    }
}

#[test]
fn a_racy_entry_with_other_content_of_the_same_size_does_not_match() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"new", b"old", 1_000).with_file_mtime(seconds(1_000));
    let scan = scan_working_tree(&index, dir.path());
    assert!(!scan.all_match());
}

#[test]
fn a_racy_entry_with_the_recorded_content_matches() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"old", b"old", 1_000).with_file_mtime(seconds(1_000));
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_older_than_the_index_matches_without_the_content() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"new", b"old", 1_000).with_file_mtime(seconds(1_001));
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_newer_than_the_index_matches_without_the_content() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"new", b"old", 1_001).with_file_mtime(seconds(1_000));
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_index_without_a_file_mtime_has_no_racy_entry() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"new", b"old", 1_000);
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn the_validator_without_a_scan_rejects_a_racy_entry_with_other_content() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"new", b"old", 1_000).with_file_mtime(seconds(1_000));
    let stored = index
        .oid_pairs()
        .map(|(path, oid)| (path.to_owned(), *oid))
        .collect();
    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
}

#[test]
fn the_validator_without_a_scan_accepts_a_racy_entry_with_the_recorded_content() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"old", b"old", 1_000).with_file_mtime(seconds(1_000));
    let stored = index
        .oid_pairs()
        .map(|(path, oid)| (path.to_owned(), *oid))
        .collect();
    let validator = CacheValidator::new(&index, &stored);
    assert!(validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
}

#[test]
fn a_racy_symlink_matches_when_the_oid_is_the_hash_of_its_target() {
    let dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("target.rs", dir.path().join("link.rs")).unwrap();
    let size = "target.rs".len() as u32;
    let mtime_sec = std::fs::symlink_metadata(dir.path().join("link.rs"))
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let index = GitIndex::from_entries(vec![IndexEntry {
        path: bstr::BString::from("link.rs"),
        oid: blob_oid(b"target.rs"),
        stat: IndexStat {
            mtime_sec: mtime_sec as u32,
            mtime_nsec: 0,
            size,
        },
    }])
    .with_file_mtime(seconds(mtime_sec));
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

struct EditedAfterIndexWrite {
    dir: tempfile::TempDir,
    index: GitIndex,
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=tester",
            "-c",
            "user.email=tester@example.invalid",
        ])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn committed_file_edited_with_the_recorded_mtime(
    index_mtime_sec_offset: i64,
) -> EditedAfterIndexWrite {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.rs");
    git(dir.path(), &["init", "-q"]);
    std::fs::write(&file, b"old").unwrap();
    set_modified(&file, SystemTime::now() - Duration::from_secs(100));
    git(dir.path(), &["add", "a.rs"]);
    git(dir.path(), &["commit", "-q", "-m", "add a.rs"]);

    let index_path = dir.path().join(".git/index");
    let written = GitIndex::parse(&std::fs::read(&index_path).unwrap()).unwrap();
    let stat = written.entries()[0].stat;
    let entry_mtime =
        seconds(u64::from(stat.mtime_sec)) + Duration::from_nanos(stat.mtime_nsec.into());

    std::fs::write(&file, b"new").unwrap();
    set_modified(&file, entry_mtime);
    let index_mtime = seconds(
        u64::from(stat.mtime_sec)
            .checked_add_signed(index_mtime_sec_offset)
            .unwrap(),
    );
    set_modified(&index_path, index_mtime);

    let index = GitIndex::parse(&std::fs::read(&index_path).unwrap())
        .unwrap()
        .with_file_mtime(std::fs::metadata(&index_path).unwrap().modified().unwrap());
    EditedAfterIndexWrite { dir, index }
}

fn is_unchanged_by_the_validator(state: &EditedAfterIndexWrite) -> bool {
    let stored = state
        .index
        .oid_pairs()
        .map(|(path, oid)| (path.to_owned(), *oid))
        .collect();
    CacheValidator::new(&state.index, &stored)
        .is_unchanged(&state.dir.path().join("a.rs"), state.dir.path())
}

#[test]
fn an_entry_newer_than_the_index_file_is_trusted_without_a_hash() {
    let state = committed_file_edited_with_the_recorded_mtime(-10);
    assert!(state.index.file_mtime_sec().unwrap() < state.index.entries()[0].stat.mtime_sec);
    assert!(scan_working_tree(&state.index, state.dir.path()).all_match());
    assert!(is_unchanged_by_the_validator(&state));
}

#[test]
fn an_entry_in_the_second_of_the_index_file_is_hashed_and_found_dirty() {
    let state = committed_file_edited_with_the_recorded_mtime(0);
    assert_eq!(
        state.index.file_mtime_sec().unwrap(),
        state.index.entries()[0].stat.mtime_sec
    );
    assert!(!scan_working_tree(&state.index, state.dir.path()).all_match());
    assert!(!is_unchanged_by_the_validator(&state));
}

fn smudged_entry(
    dir: &std::path::Path,
    content: &[u8],
    recorded: &[u8],
    mtime_sec: u64,
) -> GitIndex {
    std::fs::write(dir.join("a.rs"), content).unwrap();
    set_modified(&dir.join("a.rs"), seconds(mtime_sec + 500));
    GitIndex::from_entries(vec![IndexEntry {
        path: bstr::BString::from("a.rs"),
        oid: blob_oid(recorded),
        stat: IndexStat {
            mtime_sec: mtime_sec as u32,
            mtime_nsec: 0,
            size: 0,
        },
    }])
}

#[test]
fn an_entry_that_git_smudged_to_size_zero_matches_when_the_content_is_the_recorded_one() {
    let dir = tempfile::tempdir().unwrap();
    let index = smudged_entry(dir.path(), b"old", b"old", 1_000);
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_that_git_smudged_to_size_zero_does_not_match_other_content() {
    let dir = tempfile::tempdir().unwrap();
    let index = smudged_entry(dir.path(), b"new", b"old", 1_000);
    assert!(!scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_with_another_mtime_matches_when_the_content_is_the_recorded_one() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"old", b"old", 1_000);
    set_modified(&dir.path().join("a.rs"), seconds(2_000));
    assert!(scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_with_another_mtime_does_not_match_other_content_of_the_same_size() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"old", b"old", 1_000);
    std::fs::write(dir.path().join("a.rs"), b"new").unwrap();
    set_modified(&dir.path().join("a.rs"), seconds(2_000));
    assert!(!scan_working_tree(&index, dir.path()).all_match());
}

#[test]
fn an_entry_with_another_size_does_not_match_and_is_not_hashed() {
    let dir = tempfile::tempdir().unwrap();
    let index = tracked_file(dir.path(), b"old", b"old", 1_000);
    std::fs::write(dir.path().join("a.rs"), b"older").unwrap();
    set_modified(&dir.path().join("a.rs"), seconds(1_000));
    let scan = scan_working_tree(&index, dir.path());
    assert!(!scan.all_match());
    assert_eq!(scan.hashed_entries(), 0);
}
