use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::annotations::TypeTag;
use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_graph::cached_builder::{CachedBuildResult, CachedGraphBuilder};
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use soll_store::plugin_store::{
    write_snapshot, PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};
use soll_store::types::CachedAnnotation;
use tempfile::TempDir;

const SOURCE_HASH: &str = "plugin-snapshot-cache-test-source-hash";
const CHUNK: &str = ".soll/chunks/main.js";
const OTHER_CHUNK: &str = ".soll/chunks/other.js";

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
    std::fs::create_dir_all(root.join("e2e")).unwrap();
    std::fs::write(root.join("src/a.ts"), "export const a = 1;\n").unwrap();
    std::fs::write(root.join("src/b.ts"), "export const b = 2;\n").unwrap();
    std::fs::write(root.join("e2e/one.spec.ts"), "export const one = 1;\n").unwrap();
    std::fs::write(root.join("e2e/two.spec.ts"), "export const two = 2;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial"]);
    dir
}

fn config() -> SollConfig {
    let mut config = SollConfig::default();
    config.analysis.bundler = true;
    config.analysis.browser_test = true;
    config
}

fn chunk_node(path: &str) -> PluginNode {
    let payload = postcard::to_allocvec("chunk").expect("encode annotation");
    let mut value = vec![TypeTag::String as u8];
    value.extend_from_slice(&payload);
    PluginNode {
        path: path.to_owned(),
        annotations: vec![CachedAnnotation {
            key: "type".to_owned(),
            value,
        }],
    }
}

fn snapshot(nodes: Vec<PluginNode>, edges: &[(&str, &str)]) -> PluginSnapshot {
    PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes,
        edges: edges
            .iter()
            .map(|(from, to)| PluginEdge {
                from: (*from).to_owned(),
                to: (*to).to_owned(),
            })
            .collect(),
    }
}

fn write_bundler(root: &Path, chunk: &str, edges: &[(&str, &str)]) {
    write_snapshot(root, "bundler", &snapshot(vec![chunk_node(chunk)], edges))
        .expect("write bundler");
}

fn write_browser_test(root: &Path, edges: &[(&str, &str)]) {
    write_snapshot(root, "browser-test", &snapshot(Vec::new(), edges)).expect("write browser-test");
}

fn edges_of(built: &CachedBuildResult) -> BTreeSet<String> {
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

fn warm_edges(root: &Path) -> BTreeSet<String> {
    let cache = Arc::new(GitCache::open(root).expect("git cache"));
    let mut reducers = ReducerCache::new();
    let built = CachedGraphBuilder::new(root, config())
        .with_git_cache(cache)
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("warm build");
    edges_of(&built)
}

fn fresh_edges(root: &Path) -> BTreeSet<String> {
    let mut reducers = ReducerCache::new();
    let built = CachedGraphBuilder::new(root, config())
        .with_source_hash(SOURCE_HASH.to_owned())
        .build(&OsFs, &mut reducers)
        .expect("fresh build");
    edges_of(&built)
}

fn edge(from: &str, to: &str) -> String {
    format!("{from}->{to}")
}

#[test]
fn a_new_bundler_snapshot_at_the_same_head_replaces_the_cached_chunk_edges() {
    let dir = init_repo();
    let root = dir.path();
    write_bundler(root, CHUNK, &[(CHUNK, "src/a.ts")]);
    warm_edges(root);
    warm_edges(root);
    assert!(warm_edges(root).contains(&edge(CHUNK, "src/a.ts")));

    write_bundler(root, OTHER_CHUNK, &[(OTHER_CHUNK, "src/b.ts")]);

    let warm = warm_edges(root);
    assert_eq!(warm, fresh_edges(root));
    assert!(warm.contains(&edge(OTHER_CHUNK, "src/b.ts")), "{warm:?}");
    assert!(
        !warm.iter().any(|e| e.starts_with(&format!("{CHUNK}->"))),
        "{warm:?}"
    );
}

#[test]
fn a_new_browser_test_snapshot_at_the_same_head_replaces_the_cached_test_edges() {
    let dir = init_repo();
    let root = dir.path();
    write_bundler(root, CHUNK, &[(CHUNK, "src/a.ts")]);
    write_browser_test(root, &[("e2e/one.spec.ts", CHUNK)]);
    warm_edges(root);
    warm_edges(root);
    assert!(warm_edges(root).contains(&edge("e2e/one.spec.ts", CHUNK)));

    write_browser_test(root, &[("e2e/two.spec.ts", CHUNK)]);

    let warm = warm_edges(root);
    assert_eq!(warm, fresh_edges(root));
    assert!(warm.contains(&edge("e2e/two.spec.ts", CHUNK)), "{warm:?}");
    assert!(!warm.contains(&edge("e2e/one.spec.ts", CHUNK)), "{warm:?}");
}
