use std::fs;
use std::process::Command;

use soll_discovery::{DiscoveryMode, DiscoveryOptions, GitSourceDiscovery, SourceDiscovery};
use tempfile::TempDir;

/// Create a git repo in a temp dir with the given files committed.
///
/// Disables GPG/SSH commit signing to avoid blocking on credential prompts
/// (e.g. 1Password) when global git config has `commit.gpgsign = true`.
fn setup_repo(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();

    Command::new("git")
        .args(["init"])
        .current_dir(root)
        .output()
        .unwrap();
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

    for (path, content) in files {
        let file_path = root.join(path);
        if let Some(parent) = file_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&file_path, content).unwrap();
    }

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
fn git_all_includes_untracked_files() {
    let dir = setup_repo(&[("tracked.ts", "")]);
    // Add an untracked file AFTER commit
    fs::write(dir.path().join("untracked.ts"), "").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    assert_eq!(snapshot.all_files.len(), 2);
    let names: Vec<String> = snapshot
        .all_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert!(names.contains(&"tracked.ts".to_string()));
    assert!(names.contains(&"untracked.ts".to_string()));
}

#[test]
fn git_all_includes_modified_files() {
    let dir = setup_repo(&[("a.ts", "original")]);
    // Modify the tracked file
    fs::write(dir.path().join("a.ts"), "modified").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    assert_eq!(snapshot.all_files.len(), 1);
}

#[test]
fn git_all_deduplicates() {
    let dir = setup_repo(&[("a.ts", "original")]);
    // Modified tracked file appears only once
    fs::write(dir.path().join("a.ts"), "modified").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    let count = snapshot
        .all_files
        .iter()
        .filter(|p| p.file_name().unwrap().to_str() == Some("a.ts"))
        .count();
    assert_eq!(count, 1);
}

#[test]
fn git_all_filters_applied() {
    let dir = setup_repo(&[("a.ts", "")]);
    fs::write(dir.path().join("b.rs"), "").unwrap(); // untracked .rs

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        extensions: Some(vec!["ts".into()]),
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    assert_eq!(snapshot.all_files.len(), 1);
}

#[test]
fn auto_uses_git_all_outside_ci() {
    if soll_discovery::ci::is_ci() {
        // Auto mode delegates to GitTracked in CI, which excludes untracked files.
        return;
    }
    // In test env (not CI), Auto should delegate to GitAll and include untracked files.
    let dir = setup_repo(&[("a.ts", "")]);
    fs::write(dir.path().join("untracked.ts"), "").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::Auto,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    // Auto → GitAll in non-CI env, so untracked file should be included
    assert_eq!(snapshot.all_files.len(), 2);
}

#[test]
fn git_all_ignores_gitignored_files() {
    let dir = setup_repo(&[("a.ts", "")]);
    // Add .gitignore and an ignored file
    fs::write(dir.path().join(".gitignore"), "ignored.ts\n").unwrap();
    fs::write(dir.path().join("ignored.ts"), "").unwrap();
    fs::write(dir.path().join("not_ignored.ts"), "").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    let names: Vec<String> = snapshot
        .all_files
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().to_string())
        .collect();
    assert!(
        !names.contains(&"ignored.ts".to_string()),
        "gitignored files should be excluded"
    );
    assert!(
        names.contains(&"not_ignored.ts".to_string()),
        "non-ignored untracked files should be included"
    );
}

#[test]
fn git_all_includes_untracked_files_in_subdirectories() {
    let dir = setup_repo(&[("src/tracked.ts", "")]);
    // Add an untracked file in a new subdirectory
    fs::create_dir_all(dir.path().join("lib")).unwrap();
    fs::write(dir.path().join("lib/new.ts"), "").unwrap();

    let mut disco = GitSourceDiscovery::new();
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };
    let snapshot = disco.discover(dir.path(), &options).unwrap();

    let names: Vec<String> = snapshot
        .all_files
        .iter()
        .map(|p| {
            p.strip_prefix(dir.path())
                .unwrap()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    assert!(names.contains(&"src/tracked.ts".to_string()));
    assert!(names.contains(&"lib/new.ts".to_string()));
}
