use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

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

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    for (path, content) in [
        ("src/b.ts", "export type T = number;\n"),
        (
            "src/a.ts",
            "import type { T } from './b';\nexport const a: T = 1;\n",
        ),
        ("src/a.test.ts", "import { a } from './a';\na;\n"),
        ("src/v.ts", "export const v = 1;\n"),
        (
            "src/w.ts",
            "import { v } from './v';\nexport const w = v;\n",
        ),
        ("src/w.test.ts", "import { w } from './w';\nw;\n"),
    ] {
        std::fs::write(root.join(path), content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn affected(root: &Path, changed: &str, extra: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .args(extra)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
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

#[test]
fn task_selection_cli_default_keeps_a_type_only_edge() {
    let repo = init_repo();
    let files = affected(repo.path(), "src/b.ts", &[]);
    assert!(files.contains("src/a.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_typecheck_task_keeps_a_type_only_edge() {
    let repo = init_repo();
    let files = affected(repo.path(), "src/b.ts", &["--task", "typecheck"]);
    assert!(files.contains("src/a.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_test_task_drops_a_type_only_edge() {
    let repo = init_repo();
    let files = affected(repo.path(), "src/b.ts", &["--task", "test"]);
    assert!(!files.contains("src/a.test.ts"), "selected: {files:?}");
    assert!(!files.contains("src/a.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_test_task_keeps_a_runtime_edge() {
    let repo = init_repo();
    let files = affected(repo.path(), "src/v.ts", &["--task", "test"]);
    assert!(files.contains("src/w.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_explain_follows_the_task() {
    let repo = init_repo();
    let files = affected(repo.path(), "src/b.ts", &["--task", "test", "--explain"]);
    assert!(!files.contains("src/a.test.ts"), "selected: {files:?}");
    let files = affected(repo.path(), "src/b.ts", &["--explain"]);
    assert!(files.contains("src/a.test.ts"), "selected: {files:?}");
}
