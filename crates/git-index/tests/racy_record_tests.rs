use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use soll_git_index::racy_record::{filesystem_clock, stamp_of, RacyRecord};
use soll_git_index::{scan_working_tree_recorded, GitIndex};

struct Repo {
    dir: tempfile::TempDir,
    record_dir: tempfile::TempDir,
}

impl Repo {
    fn root(&self) -> &Path {
        self.dir.path()
    }

    fn record_dir(&self) -> &Path {
        self.record_dir.path()
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root().join(name)
    }

    fn index(&self) -> GitIndex {
        let path = self.root().join(".git/index");
        let bytes = std::fs::read(&path).unwrap();
        GitIndex::parse(&bytes)
            .unwrap()
            .with_file_mtime(std::fs::metadata(&path).unwrap().modified().unwrap())
    }

    fn scan(&self) -> (bool, usize) {
        wait_for_the_next_tick(self.record_dir());
        self.scan_without_waiting()
    }

    fn scan_without_waiting(&self) -> (bool, usize) {
        let scan = scan_working_tree_recorded(&self.index(), self.root(), self.record_dir());
        (scan.all_match(), scan.hashed_entries())
    }

    fn add_all(&self) {
        git(self.root(), &["add", "-A"]);
    }

    fn make_index_racy(&self) {
        let index = self.index();
        let sec = index
            .entries()
            .iter()
            .map(|e| e.stat.mtime_sec)
            .max()
            .unwrap();
        set_modified(
            &self.root().join(".git/index"),
            SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(sec)),
        );
    }
}

fn git(dir: &Path, args: &[&str]) {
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

fn set_modified(path: &Path, time: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn repo_with_racy_files(count: usize, mtime: SystemTime) -> Repo {
    let repo = Repo {
        dir: tempfile::tempdir().unwrap(),
        record_dir: tempfile::tempdir().unwrap(),
    };
    git(repo.root(), &["init", "-q"]);
    for n in 0..count {
        let file = repo.file(&format!("f{n}.rs"));
        std::fs::write(&file, format!("fn f{n}() {{}}\n")).unwrap();
        set_modified(&file, mtime);
    }
    repo.add_all();
    repo.make_index_racy();
    repo
}

fn wait_for_the_next_tick(dir: &Path) {
    let start = filesystem_clock(dir).unwrap();
    while filesystem_clock(dir).unwrap() <= start {
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn an_hour_ago() -> SystemTime {
    SystemTime::now() - Duration::from_secs(3600)
}

fn in_an_hour() -> SystemTime {
    SystemTime::now() + Duration::from_secs(3600)
}

#[test]
fn the_second_scan_of_a_freshly_written_racy_tree_hashes_nothing() {
    let repo = repo_with_racy_files(5, an_hour_ago());
    assert_eq!(repo.scan(), (true, 5));
    assert_eq!(repo.scan(), (true, 0));
    assert_eq!(repo.scan(), (true, 0));
}

#[test]
fn a_changed_index_file_invalidates_the_record() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    std::fs::write(repo.file("extra.rs"), b"fn extra() {}\n").unwrap();
    set_modified(&repo.file("extra.rs"), an_hour_ago());
    repo.add_all();
    repo.make_index_racy();
    assert_eq!(repo.scan(), (true, 4));
    assert_eq!(repo.scan(), (true, 0));
}

#[test]
fn a_changed_entry_stamp_invalidates_only_that_entry() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    std::fs::hard_link(repo.file("f1.rs"), repo.file("link.rs")).unwrap();
    assert_eq!(repo.scan(), (true, 1));
}

#[test]
fn a_same_size_edit_after_the_record_is_dirty_when_the_mtime_is_restored() {
    let repo = repo_with_racy_files(2, an_hour_ago());
    let edited = repo.file("f0.rs");
    let recorded_mtime = std::fs::metadata(&edited).unwrap().modified().unwrap();
    assert_eq!(repo.scan(), (true, 2));
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    set_modified(&edited, recorded_mtime);
    assert_eq!(repo.scan(), (false, 1));
}

#[test]
fn a_dirty_entry_is_never_recorded() {
    let repo = repo_with_racy_files(2, an_hour_ago());
    let edited = repo.file("f0.rs");
    let mtime = std::fs::metadata(&edited).unwrap().modified().unwrap();
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    set_modified(&edited, mtime);
    assert_eq!(repo.scan(), (false, 2));
    assert_eq!(repo.scan(), (false, 1));
    assert_eq!(repo.scan(), (false, 1));
}

#[test]
fn an_entry_not_older_than_the_record_is_hashed_again() {
    let repo = repo_with_racy_files(2, in_an_hour());
    assert_eq!(repo.scan(), (true, 2));
    assert_eq!(repo.scan(), (true, 2));
}

#[test]
fn a_same_size_edit_in_the_tick_of_the_record_is_dirty() {
    let repo = repo_with_racy_files(1, in_an_hour());
    let edited = repo.file("f0.rs");
    let mtime = std::fs::metadata(&edited).unwrap().modified().unwrap();
    assert_eq!(repo.scan(), (true, 1));
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    set_modified(&edited, mtime);
    assert_eq!(repo.scan(), (false, 1));
}

#[test]
fn a_file_written_just_before_the_scan_and_edited_in_place_is_dirty() {
    let repo = Repo {
        dir: tempfile::tempdir().unwrap(),
        record_dir: tempfile::tempdir().unwrap(),
    };
    git(repo.root(), &["init", "-q"]);
    let file = repo.file("a.rs");
    std::fs::write(&file, b"fn a() {}\n").unwrap();
    repo.add_all();
    repo.make_index_racy();
    assert!(repo.scan_without_waiting().0);
    let mut content = std::fs::read(&file).unwrap();
    content[3] = b'b';
    std::fs::write(&file, &content).unwrap();
    assert!(!repo.scan_without_waiting().0);
}

#[test]
fn an_entry_with_a_matching_record_is_clean_without_the_content() {
    let repo = repo_with_racy_files(1, an_hour_ago());
    let edited = repo.file("f0.rs");
    let index = repo.index();
    let entry = &index.entries()[0];
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    set_modified(
        &edited,
        SystemTime::UNIX_EPOCH
            + Duration::new(u64::from(entry.stat.mtime_sec), entry.stat.mtime_nsec),
    );
    let stamp = stamp_of(&std::fs::symlink_metadata(&edited).unwrap());
    let mut record = RacyRecord::for_index(&index).unwrap();
    record.insert(entry.path.clone(), stamp, entry.oid);
    record.save(repo.record_dir());
    let scan = scan_working_tree_recorded(&index, repo.root(), repo.record_dir());
    assert_eq!((scan.all_match(), scan.hashed_entries()), (true, 0));
}

fn touch(path: &Path, seconds_ago: u64) -> SystemTime {
    let time = SystemTime::now() - Duration::from_secs(seconds_ago);
    set_modified(path, time);
    time
}

#[test]
fn a_touched_entry_with_the_recorded_content_is_clean() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    touch(&repo.file("f1.rs"), 1800);
    assert_eq!(repo.scan(), (true, 1));
}

#[test]
fn a_touched_entry_is_hashed_once_while_its_stamp_stays() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    touch(&repo.file("f1.rs"), 1800);
    assert_eq!(repo.scan(), (true, 1));
    assert_eq!(repo.scan(), (true, 0));
    assert_eq!(repo.scan(), (true, 0));
}

#[test]
fn a_touched_entry_with_other_content_of_the_same_size_is_dirty() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    let edited = repo.file("f1.rs");
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    touch(&edited, 1800);
    assert_eq!(repo.scan(), (false, 1));
}

#[test]
fn an_entry_with_another_size_is_dirty_without_hashing() {
    let repo = repo_with_racy_files(3, an_hour_ago());
    assert_eq!(repo.scan(), (true, 3));
    let edited = repo.file("f1.rs");
    let mut content = std::fs::read(&edited).unwrap();
    content.extend_from_slice(b"// more\n");
    std::fs::write(&edited, &content).unwrap();
    assert_eq!(repo.scan(), (false, 0));
}

#[test]
fn a_touched_entry_that_is_edited_in_place_afterwards_is_dirty() {
    let repo = repo_with_racy_files(2, an_hour_ago());
    let edited = repo.file("f0.rs");
    assert_eq!(repo.scan(), (true, 2));
    let touched = touch(&edited, 1800);
    assert_eq!(repo.scan(), (true, 1));
    assert_eq!(repo.scan(), (true, 0));
    let mut content = std::fs::read(&edited).unwrap();
    content[3] = b'g';
    std::fs::write(&edited, &content).unwrap();
    set_modified(&edited, touched);
    assert_eq!(repo.scan(), (false, 1));
}
