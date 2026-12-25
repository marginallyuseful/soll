use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_graph::cached_builder::{CachedBuildResult, CachedGraphBuilder};
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use tempfile::TempDir;

const SOURCE_HASH: &str = "graph-hit-content-hashes-test-source-hash";

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        out.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/a.ts"),
        "import { b } from './b';\nexport const a = b;\n",
    )
    .unwrap();
    std::fs::write(root.join("src/b.ts"), "export const b = 1;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    dir
}

fn warm_build(root: &Path) -> CachedBuildResult {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let mut reducers = ReducerCache::new();
    CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(cache)
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("warm build")
}

fn fresh_build(root: &Path) -> CachedBuildResult {
    let mut reducers = ReducerCache::new();
    CachedGraphBuilder::new(root, SollConfig::default())
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("fresh build")
}

fn sorted_hashes(built: &CachedBuildResult) -> Vec<(String, [u8; 8])> {
    let mut hashes = built.result.content_hashes.clone();
    hashes.sort();
    hashes
}

#[test]
fn a_graph_cache_hit_returns_the_content_hashes_of_a_fresh_build() {
    let dir = init_repo();
    let root = dir.path();
    warm_build(root);
    warm_build(root);

    let hit = warm_build(root);

    assert_eq!(
        hit.result.parsed_files.len(),
        0,
        "the run must be a graph hit"
    );
    let fresh = fresh_build(root);
    assert!(!sorted_hashes(&fresh).is_empty());
    assert_eq!(sorted_hashes(&hit), sorted_hashes(&fresh));
}

#[test]
fn a_moved_checkout_with_a_workspace_package_keeps_the_graph() {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path().join("before");
    std::fs::create_dir_all(root.join("libs/lib")).unwrap();
    git(&root, &["init", "--initial-branch=main"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "t"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    std::fs::write(
        root.join("package.json"),
        r#"{"name":"root","private":true,"workspaces":["libs/*"]}"#,
    )
    .unwrap();
    std::fs::write(root.join("libs/lib/package.json"), r#"{"name":"lib"}"#).unwrap();
    std::fs::write(root.join("libs/lib/index.ts"), "export const v = 1;\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "initial"]);
    warm_build(&root);
    warm_build(&root);
    assert_eq!(warm_build(&root).result.parsed_files.len(), 0);

    let moved = dir.path().join("after");
    std::fs::rename(&root, &moved).unwrap();

    assert_eq!(warm_build(&moved).result.parsed_files.len(), 0);
}
