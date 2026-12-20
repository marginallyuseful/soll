use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use tempfile::TempDir;

const SOURCE_FILES: usize = 2;

struct Observed {
    parsed_files: usize,
    tier1_hits: u64,
    tier2_hits: u64,
    misses: u64,
}

impl Observed {
    fn answered_from_the_graph_cache(&self) -> bool {
        self.parsed_files == 0
    }
}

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

fn build(root: &Path, source_hash: &str, config: &SollConfig) -> Observed {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let built = CachedGraphBuilder::new(root, config.clone())
        .with_git_cache(cache)
        .with_source_hash(source_hash.to_owned())
        .build(&OsFs, &mut ReducerCache::new())
        .expect("the graph builds");
    let observed = Observed {
        parsed_files: built.result.parsed_files.len(),
        tier1_hits: built.timing.cache_tier1_hits,
        tier2_hits: built.timing.cache_tier2_hits,
        misses: built.timing.cache_misses,
    };
    built.wait_for_flush();
    observed
}

fn warm(root: &Path, source_hash: &str, config: &SollConfig) -> Observed {
    build(root, source_hash, config);
    build(root, source_hash, config);
    build(root, source_hash, config)
}

#[test]
fn a_third_build_with_one_source_hash_answers_from_the_graph_cache() {
    let dir = init_repo();

    let third = warm(dir.path(), "soll build one", &SollConfig::default());

    assert!(third.answered_from_the_graph_cache());
}

#[test]
fn a_build_with_another_source_hash_reads_no_cache_of_the_first_build() {
    let dir = init_repo();
    let config = SollConfig::default();
    assert!(warm(dir.path(), "soll build one", &config).answered_from_the_graph_cache());

    let other = build(dir.path(), "soll build two", &config);

    assert!(
        !other.answered_from_the_graph_cache(),
        "the graph cache of another soll build answered"
    );
    assert_eq!(other.tier1_hits, 0, "a facts entry was read by path");
    assert_eq!(other.tier2_hits, 0, "a facts entry was read by content");
    assert_eq!(other.misses, SOURCE_FILES as u64);
}

#[test]
fn a_build_with_another_source_hash_writes_a_cache_that_it_reads_itself() {
    let dir = init_repo();
    let config = SollConfig::default();
    warm(dir.path(), "soll build one", &config);
    build(dir.path(), "soll build two", &config);
    build(dir.path(), "soll build two", &config);

    let third = build(dir.path(), "soll build two", &config);

    assert!(third.answered_from_the_graph_cache());
}

#[test]
fn a_build_with_another_source_hash_reads_the_cache_when_source_versioning_is_off() {
    let dir = init_repo();
    let mut config = SollConfig::default();
    config.cache.source_versioned = false;
    assert!(warm(dir.path(), "soll build one", &config).answered_from_the_graph_cache());

    let other = build(dir.path(), "soll build two", &config);

    assert!(other.answered_from_the_graph_cache());
}
