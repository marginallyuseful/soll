use std::fs;
use std::path::Path;
use std::process::Command;

use soll_core::config::SollConfig;
use soll_core::vfs::OsFs;
use soll_graph::SelectionTask;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use tempfile::TempDir;

const SOURCE: &str = "gen/src.ts";
const OUTPUT: &str = "gen/out.js";
const CONSUMER: &str = "gen/use.test.ts";
const OUTPUT_TEXT: &str = "// @soll-generated\n// @soll-source gen/src.ts\n// @soll-hash 0000000000000000\n// @end-soll-generated\nexport const x = 1;\n";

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

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn committed_repo(manifest: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--quiet", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write(root, "package.json", "{ \"name\": \"project\" }");
    write(root, "soll.toml", manifest);
    write(root, SOURCE, "export const x = 1;\n");
    write(root, OUTPUT, OUTPUT_TEXT);
    write(
        root,
        CONSUMER,
        "import { x } from \"./out.js\";\nconsole.log(x);\n",
    );
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    dir
}

fn generated_manifest() -> &'static str {
    "[plugins.generated]\nfiles = [\"gen/out.js\"]\n"
}

fn build(root: &Path, config: Option<SollConfig>) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string_lossy().into_owned(),
        files: Vec::new(),
        base_ref: None,
        config,
    };
    SollInner::build(input, &OsFs).expect("the graph builds").0
}

fn affected(inner: &SollInner, changed: &str) -> Vec<String> {
    inner
        .get_affected_files(&[changed.to_string()], SelectionTask::Test)
        .affected_files
        .into_iter()
        .map(|file| file.path)
        .collect()
}

fn assert_selects_generated(paths: &[String]) {
    for expected in [OUTPUT, CONSUMER] {
        assert!(paths.contains(&expected.to_string()), "{paths:?}");
    }
}

#[test]
fn napi_build_selects_the_generated_file_of_a_changed_source() {
    let dir = committed_repo(generated_manifest());
    let inner = build(dir.path(), Some(SollConfig::default()));
    assert_selects_generated(&affected(&inner, SOURCE));
}

#[test]
fn napi_build_without_a_config_selects_the_generated_file_of_a_changed_source() {
    let dir = committed_repo(generated_manifest());
    let inner = build(dir.path(), None);
    assert_selects_generated(&affected(&inner, SOURCE));
}

#[test]
fn napi_rebuild_selects_the_generated_file_of_a_changed_source() {
    let dir = committed_repo(generated_manifest());
    let root = dir.path();
    let mut inner = build(root, Some(SollConfig::default()));
    write(root, SOURCE, "export const x = 2;\n");
    inner.rebuild(vec![root.join(SOURCE)], &OsFs);
    assert_selects_generated(&affected(&inner, SOURCE));
}

#[test]
fn napi_deleted_source_selects_the_generated_file() {
    let dir = committed_repo(generated_manifest());
    let root = dir.path();
    git(root, &["rm", "--quiet", SOURCE]);
    let inner = build(root, Some(SollConfig::default()));
    assert_selects_generated(&affected(&inner, SOURCE));
}

#[test]
fn napi_build_without_a_generated_section_keeps_the_default_edges() {
    let dir = committed_repo("");
    let inner = build(dir.path(), Some(SollConfig::default()));
    let paths = affected(&inner, OUTPUT);
    assert!(paths.contains(&CONSUMER.to_string()), "{paths:?}");
    assert!(!affected(&inner, SOURCE).contains(&OUTPUT.to_string()));
}
