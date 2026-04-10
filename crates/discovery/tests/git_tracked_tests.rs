use std::fs;
use std::process::Command;

use filescope_discovery::{DiscoveryMode, DiscoveryOptions, GitSourceDiscovery, SourceDiscovery};
use tempfile::TempDir;

/// Create a temporary git repository with the given files committed.
///
/// Each entry in `files` is a `(relative_path, content)` pair. The helper
/// initialises a git repo, writes all files to disk, stages them, and
/// creates an initial commit so the index is fully populated.
/// Disables GPG/SSH commit signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn setup_repo(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    // Initialise git repo
    Command::new("git")
        .args(["init"])
        .current_dir(root)
        .output()
        .unwrap();

    // Configure user for the commit
    Command::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(root)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(root)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "commit.gpgsign", "false"])
        .current_dir(root)
        .output()
        .unwrap();

    // Create files on disk
    for (path, content) in files {
        let file_path = root.join(path);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&file_path, content).unwrap();
    }

    // Stage and commit
    Command::new("git")
        .args(["add", "."])
        .current_dir(root)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "initial"])
        .current_dir(root)
        .output()
        .unwrap();

    dir
}

#[test]
fn git_tracked_returns_index_entries() {
    let dir = setup_repo(&[("src/a.ts", ""), ("src/b.tsx", ""), ("lib.rs", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert_eq!(snapshot.all_files.len(), 3);
}

#[test]
fn git_tracked_paths_are_absolute() {
    let dir = setup_repo(&[("foo.ts", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    for path in &snapshot.all_files {
        assert!(
            path.is_absolute(),
            "Expected absolute path, got: {}",
            path.display()
        );
    }
}

#[test]
fn git_tracked_filters_by_extension() {
    let dir = setup_repo(&[("a.ts", ""), ("b.rs", ""), ("c.tsx", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert_eq!(snapshot.all_files.len(), 1);
    assert!(snapshot.all_files[0].to_string_lossy().ends_with("a.ts"));
}

#[test]
fn git_tracked_filters_by_exclude() {
    let dir = setup_repo(&[("src/a.ts", ""), ("vendor/b.ts", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        exclude: vec!["vendor/".into()],
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert_eq!(snapshot.all_files.len(), 1);
    assert!(snapshot.all_files[0]
        .to_string_lossy()
        .ends_with("src/a.ts"));
}

#[test]
fn git_tracked_empty_repo() {
    let dir = TempDir::new().unwrap();

    // Initialise an empty git repo — no commits, no index entries.
    Command::new("git")
        .args(["init"])
        .current_dir(dir.path())
        .output()
        .unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert!(snapshot.all_files.is_empty());
}

#[test]
fn git_tracked_changed_files_is_none() {
    let dir = setup_repo(&[("a.ts", "")]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert!(
        snapshot.changed_files.is_none(),
        "GitTracked should not produce changed_files"
    );
}

#[test]
fn git_tracked_subdirectory_files() {
    let dir = setup_repo(&[
        ("src/components/button.tsx", ""),
        ("src/utils/helpers.ts", ""),
        ("tests/test.ts", ""),
    ]);
    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitTracked,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();
    assert_eq!(snapshot.all_files.len(), 3);
    // All paths should be under the repo root
    for path in &snapshot.all_files {
        assert!(path.starts_with(dir.path()));
    }
}

#[test]
fn git_tracked_default_impl() {
    // Ensure Default trait is implemented (compile-time check exercised at runtime).
    let _disco: GitSourceDiscovery = GitSourceDiscovery::default();
}
