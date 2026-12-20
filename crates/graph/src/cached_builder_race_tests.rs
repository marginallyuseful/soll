use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_store::git_cache::GitCache;
use tempfile::TempDir;

use crate::cached_builder::CachedGraphBuilder;
use crate::reducer::cache::ReducerCache;

const SOURCE_HASH: &str = "early-scan-race-test-source-hash";
const EDITED: &str = "src/b.ts";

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

fn build(root: &Path, after_early_scan: Option<Box<dyn FnOnce() + Send>>) {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let mut reducers = ReducerCache::new();
    let mut builder = CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(cache)
        .with_source_hash(SOURCE_HASH.to_owned());
    builder.after_early_scan = after_early_scan;
    builder.build(&OsFs, &mut reducers).expect("build");
}

fn manifest_count(root: &Path) -> usize {
    std::fs::read_dir(root.join(".git/soll/manifests"))
        .expect("manifests dir")
        .count()
}

fn repo_with_manifest_for_parent_commit() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.ts"), "export const a = 1;\n").unwrap();
    std::fs::write(
        root.join(EDITED),
        "import { a } from './a';\nexport const b = a;\n",
    )
    .unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    build(root, None);
    assert_eq!(manifest_count(root), 1);
    std::fs::write(
        root.join(EDITED),
        "import { a } from './a';\nexport const b = a + 1;\n",
    )
    .unwrap();
    git(root, &["commit", "-am", "change b"]);
    dir
}

#[test]
fn clean_tree_writes_the_manifest_for_head() {
    let dir = repo_with_manifest_for_parent_commit();
    build(dir.path(), None);
    assert_eq!(manifest_count(dir.path()), 2);
}

#[test]
fn file_edited_after_the_early_scan_does_not_get_a_manifest() {
    let dir = repo_with_manifest_for_parent_commit();
    let root = dir.path().to_path_buf();
    let edit = Box::new(move || {
        std::fs::write(
            root.join(EDITED),
            "import { a } from './a';\nimport { c } from './c';\nexport const b = a + c;\n",
        )
        .unwrap();
    });
    build(dir.path(), Some(edit));
    assert_eq!(manifest_count(dir.path()), 1);
}
