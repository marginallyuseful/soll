//! Integration tests for `CacheValidator`.
//!
//! Each test exercises a distinct branch of `CacheValidator::is_unchanged`.
//! Temp directories are created with `tempfile::TempDir` so test files are
//! cleaned up automatically.

use std::collections::HashMap;

use soll_git_index::{scan_working_tree, CacheValidator, GitIndex, IndexEntry, IndexStat};

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Build an `IndexEntry` with the given path, OID, and stat fields.
///
/// Sets `mtime_nsec` to 0 so `IndexStat::matches` only compares seconds,
/// making the tests simpler.
fn make_entry(path: &str, oid: [u8; 20], mtime_sec: u32, size: u32) -> IndexEntry {
    IndexEntry {
        path: bstr::BString::from(path),
        oid,
        stat: IndexStat {
            mtime_sec,
            mtime_nsec: 0,
            size,
        },
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

/// When the stored OID differs from the current index OID the file is stale.
///
/// Scenario: cache has OID `[0xBB; 20]` but the index now records `[0xAA; 20]`
/// — the file was re-staged since the last cache write.
#[test]
fn changed_when_oid_differs() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("src/lib.rs");
    std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    std::fs::write(&file_path, b"content").unwrap();

    // Index records OID [0xAA; 20].
    let index = GitIndex::from_entries(vec![make_entry("src/lib.rs", [0xAA; 20], 0, 7)]);

    // Stored snapshot has a different OID.
    let stored: HashMap<String, [u8; 20]> = [("src/lib.rs".to_owned(), [0xBB; 20])]
        .into_iter()
        .collect();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, dir.path()));
}

/// A file that is not tracked by the index at all is never cache-eligible.
///
/// Scenario: the index is empty but the file exists on disk — it's untracked.
#[test]
fn changed_when_file_not_in_index() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("untracked.rs");
    std::fs::write(&file_path, b"hello").unwrap();

    let index = GitIndex::from_entries(vec![]);
    let stored: HashMap<String, [u8; 20]> = HashMap::new();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, dir.path()));
}

/// A file present in the index but absent from disk is stale.
///
/// Scenario: the file was deleted from the working tree without a `git rm`.
#[test]
fn changed_when_file_deleted() {
    let dir = tempfile::tempdir().unwrap();
    // Intentionally do NOT create the file on disk.
    let file_path = dir.path().join("deleted.rs");

    let oid = [0x42; 20];
    let index = GitIndex::from_entries(vec![make_entry("deleted.rs", oid, 0, 0)]);
    let stored: HashMap<String, [u8; 20]> = [("deleted.rs".to_owned(), oid)].into_iter().collect();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, dir.path()));
}

/// A file whose path is in the index but absent from `stored_oids` is stale.
///
/// Scenario: the file is tracked by git but was never written to the cache,
/// e.g. it's a newly added file that hasn't been parsed yet.
#[test]
fn changed_when_not_in_stored_oids() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("new_file.rs");
    std::fs::write(&file_path, b"new").unwrap();

    let oid = [0x11; 20];
    let index = GitIndex::from_entries(vec![make_entry("new_file.rs", oid, 0, 3)]);
    // stored_oids is empty — the file has no cached entry.
    let stored: HashMap<String, [u8; 20]> = HashMap::new();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, dir.path()));
}

/// A file whose OIDs match but whose on-disk size differs from the index stat
/// is stale.
///
/// Scenario: the file was modified in the working tree without `git add`.
/// The index still holds the old OID and stat, but the file is now larger.
#[test]
fn unchanged_stat_mismatch_returns_false() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("modified.rs");

    // Write 10 bytes to disk.
    std::fs::write(&file_path, b"0123456789").unwrap();

    let oid = [0x99; 20];
    // Index records size 5 — mismatches the 10 bytes on disk.
    let index = GitIndex::from_entries(vec![make_entry("modified.rs", oid, 0, 5)]);
    let stored: HashMap<String, [u8; 20]> = [("modified.rs".to_owned(), oid)].into_iter().collect();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.is_unchanged(&file_path, dir.path()));
}

/// When all index OIDs match the stored snapshot, `has_oid_changes` returns false.
///
/// Scenario: cache was written after the last `git add`; nothing has changed.
#[test]
fn has_oid_changes_returns_false_when_oids_match() {
    let oid = [0xAA; 20];
    let index = GitIndex::from_entries(vec![
        make_entry("src/lib.rs", oid, 0, 10),
        make_entry("src/main.rs", oid, 0, 20),
    ]);
    let stored: HashMap<String, [u8; 20]> = [
        ("src/lib.rs".to_owned(), oid),
        ("src/main.rs".to_owned(), oid),
    ]
    .into_iter()
    .collect();

    let validator = CacheValidator::new(&index, &stored);
    assert!(!validator.has_oid_changes());
}

/// When at least one index OID differs from the stored snapshot, `has_oid_changes` returns true.
///
/// Scenario: `src/lib.rs` was re-staged since the last cache write — its OID changed.
#[test]
fn has_oid_changes_returns_true_when_oid_differs() {
    let oid_a = [0xAA; 20];
    let oid_b = [0xBB; 20];
    // Index now records oid_b for src/lib.rs.
    let index = GitIndex::from_entries(vec![make_entry("src/lib.rs", oid_b, 0, 10)]);
    // Stored snapshot still has oid_a.
    let stored: HashMap<String, [u8; 20]> =
        [("src/lib.rs".to_owned(), oid_a)].into_iter().collect();

    let validator = CacheValidator::new(&index, &stored);
    assert!(validator.has_oid_changes());
}

/// When the index contains a file not present in the stored snapshot, `has_oid_changes` returns true.
///
/// Scenario: a new file was added to the index after the last cache write.
#[test]
fn has_oid_changes_returns_true_when_file_is_new() {
    let oid = [0xCC; 20];
    // Index has new_file.rs but stored snapshot is empty.
    let index = GitIndex::from_entries(vec![make_entry("new_file.rs", oid, 0, 5)]);
    let stored: HashMap<String, [u8; 20]> = HashMap::new();

    let validator = CacheValidator::new(&index, &stored);
    assert!(validator.has_oid_changes());
}

fn entry_with_disk_stat(root: &std::path::Path, path: &str, oid: [u8; 20]) -> IndexEntry {
    let meta = std::fs::symlink_metadata(root.join(path)).unwrap();
    let modified = meta
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    IndexEntry {
        path: bstr::BString::from(path),
        oid,
        stat: IndexStat {
            mtime_sec: modified.as_secs() as u32,
            mtime_nsec: modified.subsec_nanos(),
            size: meta.len() as u32,
        },
    }
}

fn stored_for(index: &GitIndex) -> HashMap<String, [u8; 20]> {
    index
        .oid_pairs()
        .map(|(path, oid)| (path.to_owned(), *oid))
        .collect()
}

#[test]
fn scan_reports_every_entry_of_an_untouched_tree_as_matching() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), b"one").unwrap();
    std::fs::write(dir.path().join("b.rs"), b"two").unwrap();
    let index = GitIndex::from_entries(vec![
        entry_with_disk_stat(dir.path(), "a.rs", [1; 20]),
        entry_with_disk_stat(dir.path(), "b.rs", [2; 20]),
    ]);
    let mut validator = CacheValidator::new(&index, &stored_for(&index));
    let scan = scan_working_tree(&index, dir.path());
    validator.apply_scan(&index, &scan);
    assert!(scan.all_match());
    assert!(validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
    assert!(validator.is_unchanged(&dir.path().join("b.rs"), dir.path()));
}

#[test]
fn scan_separates_a_file_whose_stat_differs_but_whose_content_is_the_same() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), b"one").unwrap();
    std::fs::write(dir.path().join("b.rs"), b"two").unwrap();
    let index = GitIndex::from_entries(vec![
        entry_with_disk_stat(dir.path(), "a.rs", [1; 20]),
        entry_with_disk_stat(dir.path(), "b.rs", [2; 20]),
    ]);
    let mut validator = CacheValidator::new(&index, &stored_for(&index));
    let touched = std::fs::File::options()
        .write(true)
        .open(dir.path().join("b.rs"))
        .unwrap();
    touched
        .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000))
        .unwrap();
    let scan = scan_working_tree(&index, dir.path());
    validator.apply_scan(&index, &scan);
    assert!(!scan.all_match());
    assert!(validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
    assert!(!validator.is_unchanged(&dir.path().join("b.rs"), dir.path()));
    assert_eq!(std::fs::read(dir.path().join("b.rs")).unwrap(), b"two");
}

#[test]
fn scan_marks_a_deleted_file_as_not_matching() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), b"one").unwrap();
    let index = GitIndex::from_entries(vec![entry_with_disk_stat(dir.path(), "a.rs", [1; 20])]);
    let mut validator = CacheValidator::new(&index, &stored_for(&index));
    std::fs::remove_file(dir.path().join("a.rs")).unwrap();
    let scan = scan_working_tree(&index, dir.path());
    validator.apply_scan(&index, &scan);
    assert!(!scan.all_match());
    assert!(!validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
}

#[test]
fn an_applied_scan_replaces_the_per_file_stat() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.rs"), b"one").unwrap();
    let index = GitIndex::from_entries(vec![entry_with_disk_stat(dir.path(), "a.rs", [1; 20])]);
    let mut validator = CacheValidator::new(&index, &stored_for(&index));
    let scan = scan_working_tree(&index, dir.path());
    validator.apply_scan(&index, &scan);
    std::fs::remove_file(dir.path().join("a.rs")).unwrap();
    assert!(validator.is_unchanged(&dir.path().join("a.rs"), dir.path()));
}

#[test]
fn an_empty_index_scans_as_matching() {
    let dir = tempfile::tempdir().unwrap();
    let index = GitIndex::from_entries(vec![]);
    assert!(scan_working_tree(&index, dir.path()).all_match());
}
