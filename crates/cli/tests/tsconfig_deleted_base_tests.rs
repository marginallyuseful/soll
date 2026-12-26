use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const APP_TEST: &str = "packages/app/src/a.test.ts";
const PLAIN_TEST: &str = "packages/plain/src/p.test.ts";
const TEST_SOURCE: &str = "export const v = 1;\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_all(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let target = root.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, content).unwrap();
    }
}

fn repo_with_deleted(files: &[(&str, &str)], deleted: &[&str]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write_all(
        root,
        &[
            (
                "package.json",
                r#"{"name":"demo","private":true,"workspaces":["packages/*"]}"#,
            ),
            ("packages/app/package.json", r#"{"name":"@demo/app"}"#),
            (APP_TEST, TEST_SOURCE),
            ("packages/plain/package.json", r#"{"name":"@demo/plain"}"#),
            ("packages/plain/tsconfig.json", r#"{"compilerOptions":{}}"#),
            (PLAIN_TEST, TEST_SOURCE),
        ],
    );
    write_all(root, files);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "base"]);
    for path in deleted {
        git(root, &["rm", "-q", path]);
    }
    git(root, &["commit", "-m", "delete"]);
    dir
}

fn affected_since_base(root: &Path) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--base",
            "HEAD~1",
            "--task",
            "test",
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        output.status.success(),
        "soll affected failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    value["data"]["files"]
        .as_array()
        .expect("files array")
        .iter()
        .map(|f| f["path"].as_str().expect("path").to_string())
        .collect()
}

fn assert_selects_app_only(repo: &TempDir) {
    let files = affected_since_base(repo.path());
    assert!(
        files.contains(APP_TEST),
        "the deleted base must select {APP_TEST}; selected: {files:?}"
    );
    assert!(
        !files.contains(PLAIN_TEST),
        "the deleted base must not select {PLAIN_TEST}; selected: {files:?}"
    );
}

#[test]
fn deleted_relative_extends_base_selects_the_test() {
    let repo = repo_with_deleted(
        &[
            (
                "tsconfig.base.json",
                r#"{"compilerOptions":{"strict":true}}"#,
            ),
            (
                "packages/app/tsconfig.json",
                r#"{"extends":"../../tsconfig.base.json"}"#,
            ),
        ],
        &["tsconfig.base.json"],
    );
    assert_selects_app_only(&repo);
}

#[test]
fn deleted_middle_of_extends_chain_selects_the_test() {
    let repo = repo_with_deleted(
        &[
            (
                "tsconfig.base.json",
                r#"{"compilerOptions":{"strict":true}}"#,
            ),
            ("config/mid.json", r#"{"extends":"../tsconfig.base.json"}"#),
            (
                "packages/app/tsconfig.json",
                r#"{"extends":"../../config/mid.json"}"#,
            ),
        ],
        &["config/mid.json"],
    );
    assert_selects_app_only(&repo);
}

#[test]
fn deleted_package_name_extends_base_selects_the_test() {
    let repo = repo_with_deleted(
        &[
            (
                "packages/tsconfig/package.json",
                r#"{"name":"@scope/tsconfig"}"#,
            ),
            (
                "packages/tsconfig/base.json",
                r#"{"compilerOptions":{"strict":true}}"#,
            ),
            (
                "packages/app/tsconfig.json",
                r#"{"extends":"@scope/tsconfig/base.json"}"#,
            ),
        ],
        &["packages/tsconfig/base.json"],
    );
    assert_selects_app_only(&repo);
}
