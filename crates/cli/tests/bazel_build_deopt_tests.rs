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

fn init_bazel_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    write_file(root, "pkg/foo/BUILD.bazel", "# targets\n");
    write_file(root, "pkg/foo/a.ts", "export const a = 1;\n");
    write_file(root, "pkg/foo/sub/b.ts", "export const b = 1;\n");
    write_file(root, "pkg/foo/nested/BUILD", "# nested targets\n");
    write_file(root, "pkg/foo/nested/c.ts", "export const c = 1;\n");
    write_file(root, "pkg/foo/nested/deep/e.ts", "export const e = 1;\n");
    write_file(root, "pkg/bar/d.ts", "export const d = 1;\n");
    write_file(root, "MODULE.bazel", "module(name = \"repo\")\n");
    write_file(root, "tools/defs.bzl", "def macro():\n    pass\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);

    dir
}

fn commit_change(root: &Path, relative: &str, content: &str) {
    write_file(root, relative, content);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change"]);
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
                .to_string()
        })
        .collect();
    paths.sort();
    paths
}

#[test]
fn build_file_change_affects_every_file_of_its_package() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "pkg/foo/BUILD.bazel", "# targets changed\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);

    assert_eq!(
        affected_paths(&envelope),
        vec!["pkg/foo/BUILD.bazel", "pkg/foo/a.ts", "pkg/foo/sub/b.ts"],
        "envelope: {envelope}"
    );
}

#[test]
fn build_file_change_does_not_include_nested_package() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "pkg/foo/BUILD.bazel", "# targets changed\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);
    let paths = affected_paths(&envelope);

    assert!(
        !paths.contains(&"pkg/foo/nested/BUILD".to_string()),
        "{paths:?}"
    );
    assert!(
        !paths.contains(&"pkg/foo/nested/c.ts".to_string()),
        "{paths:?}"
    );
    assert!(
        !paths.contains(&"pkg/foo/nested/deep/e.ts".to_string()),
        "{paths:?}"
    );
    assert!(!paths.contains(&"pkg/bar/d.ts".to_string()), "{paths:?}");
}

#[test]
fn nested_build_file_change_affects_only_the_nested_package() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "pkg/foo/nested/BUILD", "# nested changed\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);

    assert_eq!(
        affected_paths(&envelope),
        vec![
            "pkg/foo/nested/BUILD",
            "pkg/foo/nested/c.ts",
            "pkg/foo/nested/deep/e.ts"
        ],
        "envelope: {envelope}"
    );
}

#[test]
fn build_file_change_reports_a_bazel_package_deopt() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "pkg/foo/BUILD.bazel", "# targets changed\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);
    let deopts = envelope["data"]["deopts"].as_array().expect("deopts array");

    assert_eq!(deopts.len(), 1, "envelope: {envelope}");
    assert_eq!(deopts[0]["path"], "pkg/foo/BUILD.bazel");
    assert_eq!(deopts[0]["scope"], "bazel-package:pkg/foo");
}

#[test]
fn module_file_change_deopts_to_the_whole_workspace() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "MODULE.bazel", "module(name = \"renamed\")\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);

    assert_eq!(
        affected_paths(&envelope),
        vec![
            "MODULE.bazel",
            "pkg/bar/d.ts",
            "pkg/foo/BUILD.bazel",
            "pkg/foo/a.ts",
            "pkg/foo/nested/BUILD",
            "pkg/foo/nested/c.ts",
            "pkg/foo/nested/deep/e.ts",
            "pkg/foo/sub/b.ts",
            "tools/defs.bzl",
        ],
        "envelope: {envelope}"
    );
    let deopts = envelope["data"]["deopts"].as_array().expect("deopts array");
    assert_eq!(deopts[0]["scope"], "workspace");
    assert!(
        !deopts[0]["reason"].as_str().unwrap().is_empty(),
        "deopt must name a reason"
    );
}

#[test]
fn bzl_file_change_deopts_to_the_whole_workspace() {
    let dir = init_bazel_repo();
    let root = dir.path();
    commit_change(root, "tools/defs.bzl", "def macro():\n    return 1\n");

    let envelope = run_soll(root, &["affected", "--base", "baseline"]);

    assert_eq!(affected_paths(&envelope).len(), 9, "envelope: {envelope}");
    let deopts = envelope["data"]["deopts"].as_array().expect("deopts array");
    assert_eq!(deopts[0]["path"], "tools/defs.bzl");
    assert_eq!(deopts[0]["scope"], "workspace");
}
