use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const OLD_LOCK: &str = "lockfileVersion: '9.0'\npackages:\n  foo@1.0.0:\n    resolution: {integrity: sha512-foo1a==}\n  foo@2.0.0:\n    resolution: {integrity: sha512-foo2a==}\n  bar@1.0.0:\n    resolution: {integrity: sha512-bara==}\n";

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {}", args.join(" "));
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    for (path, content) in [
        ("pnpm-lock.yaml", OLD_LOCK),
        ("app-a/src/a.ts", "import 'foo';\nexport const a = 1;\n"),
        (
            "app-a/src/a.test.ts",
            "import { a } from './a';\nexport const t = a;\n",
        ),
        ("app-b/src/b.ts", "import 'bar';\nexport const b = 1;\n"),
        ("app-c/src/c.ts", "export const c = 1;\n"),
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn affected(root: &Path, task: Option<&str>) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--no-cache"]);
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let out = command
        .args(["--changed", "pnpm-lock.yaml"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn paths(envelope: &Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap().to_string())
        .collect()
}

fn check(task: Option<&str>, new_lock: &str, expected: &[&str], package: &str) {
    let dir = repo();
    let root = dir.path();
    std::fs::write(root.join("pnpm-lock.yaml"), new_lock).unwrap();
    let envelope = affected(root, task);
    let names: Vec<&str> = envelope["data"]["changedPackages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(names.contains(&package), "changedPackages: {names:?}");
    let got = paths(&envelope);
    for want in expected {
        assert!(got.iter().any(|p| p == want), "missing {want} in {got:?}");
    }
    assert!(
        !got.iter().any(|p| p == "app-c/src/c.ts"),
        "over-selected in {got:?}"
    );
}

const FIRST_VERSION_AND_BAR: &str = "lockfileVersion: '9.0'\npackages:\n  foo@1.0.0:\n    resolution: {integrity: sha512-foo1b==}\n  foo@2.0.0:\n    resolution: {integrity: sha512-foo2a==}\n  bar@1.0.0:\n    resolution: {integrity: sha512-barb==}\n";

#[test]
fn pnpm_first_of_two_versions_changes_with_another_package_default_task() {
    check(
        None,
        FIRST_VERSION_AND_BAR,
        &["app-a/src/a.ts", "app-b/src/b.ts"],
        "foo",
    );
}

#[test]
fn pnpm_first_of_two_versions_changes_with_another_package_test_task() {
    check(
        Some("test"),
        FIRST_VERSION_AND_BAR,
        &["app-a/src/a.test.ts", "app-b/src/b.ts"],
        "foo",
    );
}

const FIRST_VERSION_ONLY: &str = "lockfileVersion: '9.0'\npackages:\n  foo@1.0.0:\n    resolution: {integrity: sha512-foo1b==}\n  foo@2.0.0:\n    resolution: {integrity: sha512-foo2a==}\n  bar@1.0.0:\n    resolution: {integrity: sha512-bara==}\n";

fn check_deopt(task: Option<&str>) {
    let dir = repo();
    let root = dir.path();
    std::fs::write(root.join("pnpm-lock.yaml"), FIRST_VERSION_ONLY).unwrap();
    let envelope = affected(root, task);
    let got = paths(&envelope);
    assert!(
        got.iter().any(|p| p == "app-c/src/c.ts"),
        "workspace deopt missing in {got:?}"
    );
    assert!(!envelope["data"]["deopts"].as_array().unwrap().is_empty());
}

#[test]
fn pnpm_only_first_of_two_versions_keeps_workspace_deopt_default_task() {
    check_deopt(None);
}

#[test]
fn pnpm_only_first_of_two_versions_keeps_workspace_deopt_test_task() {
    check_deopt(Some("test"));
}
