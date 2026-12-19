use std::fs;
use std::path::Path;
use std::process::Command;

use soll_discovery::{DiscoveryMode, DiscoveryOptions, GitSourceDiscovery, SourceDiscovery};
use tempfile::TempDir;

const UNTRACKED_DIRECTORIES: usize = 24;
const FILES_PER_DIRECTORY: usize = 8;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repo_with_one_tracked_file() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    fs::write(root.join("tracked.ts"), "").unwrap();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn add_untracked_files(root: &Path) -> Vec<String> {
    let mut paths = Vec::new();
    for directory in 0..UNTRACKED_DIRECTORIES {
        fs::create_dir_all(root.join(format!("dir{directory}"))).unwrap();
        for file in 0..FILES_PER_DIRECTORY {
            let path = format!("dir{directory}/file{file}.ts");
            fs::write(root.join(&path), "").unwrap();
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

#[test]
fn deterministic_untracked_files_follow_tracked_files_in_path_order() {
    let repo = repo_with_one_tracked_file();
    let untracked_in_path_order = add_untracked_files(repo.path());
    let options = DiscoveryOptions {
        mode: DiscoveryMode::GitAll,
        ..Default::default()
    };

    let snapshot = GitSourceDiscovery::new()
        .discover(repo.path(), &options)
        .unwrap();

    let mut expected = vec!["tracked.ts".to_string()];
    expected.extend(untracked_in_path_order);
    assert_eq!(snapshot.all_files_relative, expected);
    let expected_absolute: Vec<_> = expected.iter().map(|path| repo.path().join(path)).collect();
    assert_eq!(snapshot.all_files, expected_absolute);
}
