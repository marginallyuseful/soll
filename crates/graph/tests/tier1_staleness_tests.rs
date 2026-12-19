use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use tempfile::TempDir;

const FILE_COUNT: usize = 12;
const CHANGED: &str = "src/f5.ts";
const SOURCE_HASH: &str = "tier1-staleness-test-source-hash";

struct Run {
    tier1: u64,
    tier2: u64,
    misses: u64,
    parsed: usize,
    edges: BTreeSet<String>,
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

fn source(index: usize, imports: usize) -> String {
    if index == 0 {
        return "export const v0 = 0;\n".to_owned();
    }
    format!(
        "import {{ v{imports} }} from './f{imports}';\nexport const v{index} = v{imports} + 1;\n"
    )
}

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "t@example.com"]);
    git(root, &["config", "user.name", "t"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    for i in 0..FILE_COUNT {
        std::fs::write(
            root.join(format!("src/f{i}.ts")),
            source(i, i.saturating_sub(1)),
        )
        .unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    dir
}

fn edit_changed_file(root: &Path) {
    std::fs::write(root.join(CHANGED), source(5, 0)).unwrap();
}

fn edges_of(built: &soll_graph::cached_builder::CachedBuildResult) -> BTreeSet<String> {
    let graph = &built.result.graph;
    let path_of = |id| {
        graph
            .node(id)
            .map(|n| n.path.as_str().to_owned())
            .unwrap_or_default()
    };
    graph
        .edge_arena()
        .iter()
        .map(|e| format!("{}->{}", path_of(e.from), path_of(e.to)))
        .collect()
}

fn run_with_cache(root: &Path) -> Run {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let mut reducers = ReducerCache::new();
    let built = CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(cache)
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("build");
    Run {
        tier1: built.timing.cache_tier1_hits,
        tier2: built.timing.cache_tier2_hits,
        misses: built.timing.cache_misses,
        parsed: built.result.parsed_files.len(),
        edges: edges_of(&built),
    }
}

fn cold_edges(root: &Path) -> BTreeSet<String> {
    let mut reducers = ReducerCache::new();
    let built = CachedGraphBuilder::new(root, SollConfig::default())
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("cold build");
    edges_of(&built)
}

fn warm_clean_head(root: &Path) {
    run_with_cache(root);
    run_with_cache(root);
}

fn commit_changed_file(root: &Path) {
    edit_changed_file(root);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change one file"]);
}

#[test]
fn first_run_after_a_one_file_commit_hits_tier1_for_every_other_file() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    commit_changed_file(root);

    let run = run_with_cache(root);

    assert_eq!(
        run.tier1,
        (FILE_COUNT - 1) as u64,
        "tier1={} tier2={} misses={}",
        run.tier1,
        run.tier2,
        run.misses
    );
    assert_eq!(run.tier2 + run.misses, 1, "only the changed file is read");
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn second_run_after_a_commit_is_answered_by_the_graph_cache() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    commit_changed_file(root);
    run_with_cache(root);

    let run = run_with_cache(root);

    assert_eq!(run.parsed, 0, "the graph cache answers without a pipeline");
    assert_eq!(run.tier1 + run.tier2 + run.misses, 0);
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn unstaged_edit_does_not_hit_tier1_and_matches_a_cold_build() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    edit_changed_file(root);

    let run = run_with_cache(root);

    assert!(
        run.tier1 < FILE_COUNT as u64,
        "the edited file hit tier 1: tier1={}",
        run.tier1
    );
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn staged_edit_does_not_hit_tier1_and_matches_a_cold_build() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    edit_changed_file(root);
    git(root, &["add", CHANGED]);

    let run = run_with_cache(root);

    assert!(
        run.tier1 < FILE_COUNT as u64,
        "the edited file hit tier 1: tier1={}",
        run.tier1
    );
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn reset_soft_does_not_serve_the_parent_manifest_for_the_staged_file() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    commit_changed_file(root);
    run_with_cache(root);
    run_with_cache(root);
    git(root, &["reset", "--soft", "HEAD~1"]);

    let run = run_with_cache(root);

    assert!(
        run.tier1 < FILE_COUNT as u64,
        "the staged file hit tier 1: tier1={}",
        run.tier1
    );
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn edit_after_reset_soft_does_not_hit_tier1_and_matches_a_cold_build() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    commit_changed_file(root);
    run_with_cache(root);
    run_with_cache(root);
    git(root, &["reset", "--soft", "HEAD~1"]);
    std::fs::write(root.join(CHANGED), source(5, 3)).unwrap();

    let run = run_with_cache(root);

    assert!(
        run.tier1 < FILE_COUNT as u64,
        "the edited file hit tier 1: tier1={}",
        run.tier1
    );
    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn a_clean_checkout_after_an_edit_does_not_serve_the_edited_content() {
    let dir = init_repo();
    let root = dir.path();
    warm_clean_head(root);
    edit_changed_file(root);
    run_with_cache(root);
    git(root, &["checkout", "--", CHANGED]);

    let run = run_with_cache(root);

    assert_eq!(run.edges, cold_edges(root));
}

#[test]
fn a_tracked_symlink_does_not_disable_the_graph_cache() {
    let dir = init_repo();
    let root = dir.path();
    std::os::unix::fs::symlink("f0.ts", root.join("src/link-to-f0")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "add a symlink"]);
    warm_clean_head(root);
    run_with_cache(root);

    let run = run_with_cache(root);

    assert_eq!(run.parsed, 0, "the graph cache answers without a pipeline");
}
