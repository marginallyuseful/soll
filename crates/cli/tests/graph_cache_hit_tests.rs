use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn init_typescript_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    write_file(root, "tsconfig.json", "{ \"compilerOptions\": {} }\n");
    write_file(
        root,
        "src/a.ts",
        "import { b } from \"./b\";\nexport const a = b;\n",
    );
    write_file(root, "src/b.ts", "export const b = 1;\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    dir
}

fn run_soll(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn affected_paths(envelope: &serde_json::Value) -> Vec<String> {
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| {
            f["path"]
                .as_str()
                .expect("path must be a string")
                .to_owned()
        })
        .collect();
    paths.sort();
    paths
}

fn is_graph_cache_hit(envelope: &serde_json::Value) -> bool {
    envelope["timing"].get("factsCache").is_none()
}

#[test]
fn second_run_hits_the_graph_cache_when_the_graph_has_edges_without_raw_specifier() {
    let dir = init_typescript_repo();
    let root = dir.path();
    let args = [
        "affected",
        "--provision",
        "tsconfig-paths",
        "--changed",
        "tsconfig.json",
    ];

    let first = run_soll(root, &args);
    let second = run_soll(root, &args);

    assert_eq!(
        affected_paths(&first),
        vec!["src/a.ts", "src/b.ts", "tsconfig.json"],
        "the tsconfig edges must exist: {first}"
    );
    assert!(
        !is_graph_cache_hit(&first),
        "the first run must build the graph: {first}"
    );
    assert!(
        is_graph_cache_hit(&second),
        "the second run must load the graph cache: {second}"
    );
}

#[test]
fn second_run_hits_the_graph_cache_when_the_graph_has_only_import_edges() {
    let dir = init_typescript_repo();
    let root = dir.path();
    let args = ["affected", "--changed", "src/b.ts"];

    let first = run_soll(root, &args);
    let second = run_soll(root, &args);

    assert!(
        !is_graph_cache_hit(&first),
        "the first run must build the graph: {first}"
    );
    assert!(
        is_graph_cache_hit(&second),
        "the second run must load the graph cache: {second}"
    );
}

fn rewrite_manifests_with_schema_version(root: &Path, schema_version: u32) -> usize {
    let manifests_dir = root.join(".git").join("soll").join("manifests");
    let commits = soll_store::manifest::list_manifests(&manifests_dir).unwrap();
    for commit in &commits {
        let mut manifest = soll_store::manifest::read_manifest(&manifests_dir, commit).unwrap();
        manifest.schema_version = schema_version;
        soll_store::manifest::write_manifest(&manifests_dir, commit, &manifest).unwrap();
    }
    commits.len()
}

#[test]
fn a_cache_written_with_schema_version_9_is_not_reused() {
    let dir = init_typescript_repo();
    let root = dir.path();
    let args = ["affected", "--changed", "src/b.ts"];

    run_soll(root, &args);
    let warm = run_soll(root, &args);
    assert!(
        is_graph_cache_hit(&warm),
        "the control run must load the graph cache: {warm}"
    );

    assert_eq!(rewrite_manifests_with_schema_version(root, 9), 1);
    let after_old_cache = run_soll(root, &args);

    assert!(
        !is_graph_cache_hit(&after_old_cache),
        "a graph cache of schema version 9 must not be reused: {after_old_cache}"
    );
    assert_eq!(
        affected_paths(&after_old_cache),
        vec!["src/a.ts", "src/b.ts"]
    );
}

#[test]
fn a_cache_written_with_schema_version_11_is_not_reused() {
    let dir = init_typescript_repo();
    let root = dir.path();
    let args = ["affected", "--changed", "src/b.ts"];

    run_soll(root, &args);
    let warm = run_soll(root, &args);
    assert!(
        is_graph_cache_hit(&warm),
        "the control run must load the graph cache: {warm}"
    );

    assert_eq!(rewrite_manifests_with_schema_version(root, 11), 1);
    let after_old_cache = run_soll(root, &args);

    assert!(
        !is_graph_cache_hit(&after_old_cache),
        "a graph cache of schema version 11 must not be reused: {after_old_cache}"
    );
    assert_eq!(
        affected_paths(&after_old_cache),
        vec!["src/a.ts", "src/b.ts"]
    );
}
