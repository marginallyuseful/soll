use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const OLD_LOCK: &str = "lockfileVersion: '9.0'\n\npackages:\n  bar@1.0.0:\n    resolution: {integrity: sha512-bar1==}\n  bar@2.0.0:\n    resolution: {integrity: sha512-bar2==}\n  foo@1.0.0:\n    resolution: {integrity: sha512-foo1==}\n  qux@1.0.0:\n    resolution: {integrity: sha512-qux1==}\n\nsnapshots:\n  bar@1.0.0: {}\n  bar@2.0.0: {}\n  foo@1.0.0:\n    dependencies:\n      bar: 1.0.0\n  qux@1.0.0: {}\n";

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
        ("app-b/src/b.ts", "import 'qux';\nexport const b = 1;\n"),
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

fn check(task: Option<&str>) {
    let dir = repo();
    let root = dir.path();
    let new_lock = OLD_LOCK
        .replace("      bar: 1.0.0", "      bar: 2.0.0")
        .replace("sha512-qux1==", "sha512-qux2==");
    std::fs::write(root.join("pnpm-lock.yaml"), new_lock).unwrap();
    let envelope = affected(root, task);
    let got = paths(&envelope);
    let test_file = if task == Some("test") {
        "app-a/src/a.test.ts"
    } else {
        "app-a/src/a.ts"
    };
    assert!(
        got.iter().any(|p| p == test_file),
        "missing {test_file} in {got:?}"
    );
    assert!(
        got.iter().any(|p| p == "app-b/src/b.ts"),
        "missing b in {got:?}"
    );
    assert!(
        !got.iter().any(|p| p == "app-c/src/c.ts"),
        "over-selected in {got:?}"
    );
}

#[test]
fn pnpm_snapshot_change_with_another_package_selects_users_default_task() {
    check(None);
}

#[test]
fn pnpm_snapshot_change_with_another_package_selects_users_test_task() {
    check(Some("test"));
}
