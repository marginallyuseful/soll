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

fn workspace_repo_with_unresolved_imports() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    for (path, content) in [
        (
            "soll.toml",
            "[resolve]\nfile-relative = true\ntsconfig-paths = true\nworkspaces = true\n",
        ),
        (
            "package.json",
            r#"{ "name": "demo-root", "private": true, "workspaces": ["packages/*"] }"#,
        ),
        (
            "packages/lib/package.json",
            r#"{ "name": "@demo/lib", "exports": { "./helper": "./src/helper.ts" } }"#,
        ),
        ("packages/lib/src/helper.ts", "export const helper = 1;\n"),
        ("packages/lib/src/other.ts", "export type Other = number;\n"),
        ("packages/app/package.json", r#"{ "name": "@demo/app" }"#),
        (
            "packages/app/src/type.ts",
            "import type { Other } from \"@demo/lib/other\";\nexport const x: Other = 1;\n",
        ),
        (
            "packages/app/src/inline.ts",
            "import { type Other } from \"@demo/lib/other\";\nexport const y: Other = 1;\n",
        ),
        (
            "packages/app/src/value.ts",
            "import { other } from \"@demo/lib/other\";\nexport const z = other;\n",
        ),
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

#[test]
fn task_selection_cli_test_task_drops_an_unresolved_type_only_workspace_import() {
    let repo = workspace_repo_with_unresolved_imports();
    let changed = "packages/lib/src/other.ts";
    let files = affected(repo.path(), changed, &["--task", "test"]);
    assert!(
        files.contains("packages/app/src/value.ts"),
        "selected: {files:?}"
    );
    assert!(
        !files.contains("packages/app/src/type.ts"),
        "selected: {files:?}"
    );
    assert!(
        !files.contains("packages/app/src/inline.ts"),
        "selected: {files:?}"
    );
}

#[test]
fn task_selection_cli_default_keeps_an_unresolved_type_only_workspace_import() {
    let repo = workspace_repo_with_unresolved_imports();
    let changed = "packages/lib/src/other.ts";
    let files = affected(repo.path(), changed, &[]);
    for importer in ["type", "inline", "value"] {
        let path = format!("packages/app/src/{importer}.ts");
        assert!(files.contains(&path), "selected: {files:?}");
    }
}

fn barrel_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::create_dir_all(root.join("src/lib/one")).unwrap();
    std::fs::create_dir_all(root.join("src/lib/two")).unwrap();
    for (path, content) in [
        ("src/a.ts", "export const a = 1;\n"),
        ("src/b.ts", "export const b = 2;\n"),
        (
            "src/index.ts",
            "export { a } from './a';\nexport { b } from './b';\n",
        ),
        ("src/a.test.ts", "import { a } from './index';\na;\n"),
        ("src/lib/one/a.ts", "export const a = 1;\n"),
        ("src/lib/one/index.ts", "export { a } from './a';\n"),
        ("src/lib/two/b.ts", "export const b = 2;\n"),
        ("src/lib/two/index.ts", "export { b } from './b';\n"),
        (
            "src/lib/index.ts",
            "export { a } from './one';\nexport { b } from './two';\n",
        ),
        ("src/nested.test.ts", "import { a } from './lib';\na;\n"),
        ("src/direct.test.ts", "import { a } from './a';\na;\n"),
    ] {
        std::fs::write(root.join(path), content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

#[test]
fn task_selection_cli_test_task_selects_a_test_through_an_unread_barrel_export() {
    let repo = barrel_repo();
    let files = affected(repo.path(), "src/b.ts", &["--task", "test"]);
    assert!(files.contains("src/a.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_typecheck_task_prunes_an_unread_barrel_export() {
    let repo = barrel_repo();
    let files = affected(repo.path(), "src/b.ts", &["--task", "typecheck"]);
    assert!(!files.contains("src/a.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_test_task_selects_a_test_through_a_nested_barrel() {
    let repo = barrel_repo();
    let files = affected(repo.path(), "src/lib/two/b.ts", &["--task", "test"]);
    assert!(files.contains("src/nested.test.ts"), "selected: {files:?}");
    let files = affected(repo.path(), "src/lib/two/b.ts", &["--task", "typecheck"]);
    assert!(!files.contains("src/nested.test.ts"), "selected: {files:?}");
}

#[test]
fn task_selection_cli_direct_import_selection_is_the_same_for_both_tasks() {
    let repo = barrel_repo();
    for task in ["test", "typecheck"] {
        let files = affected(repo.path(), "src/a.ts", &["--task", task]);
        assert!(files.contains("src/direct.test.ts"), "{task}: {files:?}");
        let files = affected(repo.path(), "src/b.ts", &["--task", task]);
        assert!(!files.contains("src/direct.test.ts"), "{task}: {files:?}");
    }
}
