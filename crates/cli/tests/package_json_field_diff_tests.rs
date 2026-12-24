use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const ROOT_JSON: &str = r#"{"name":"demo-root","private":true,"version":"1.0.0","scripts":{"test":"vitest"},"workspaces":["packages/*"]}"#;
const A_JSON: &str = r#"{"name":"@demo/a","version":"1.0.0","dependencies":{"lodash":"4.17.20"},"exports":{".":"./src/index.ts"}}"#;
const B_JSON: &str = r#"{"name":"@demo/b","version":"1.0.0","dependencies":{"react":"18.3.0"}}"#;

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
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write(root, "package.json", ROOT_JSON);
    write(root, "packages/a/package.json", A_JSON);
    write(root, "packages/a/src/index.ts", "export const a = 1;\n");
    write(
        root,
        "packages/a/src/index.test.ts",
        "import { a } from './index';\nexport const t = a;\n",
    );
    write(
        root,
        "packages/a/src/lodash.test.ts",
        "import lodash from 'lodash';\nexport const l = lodash;\n",
    );
    write(root, "packages/b/package.json", B_JSON);
    write(root, "packages/b/src/index.ts", "export const b = 1;\n");
    write(
        root,
        "packages/b/src/react.test.ts",
        "import react from 'react';\nexport const r = react;\n",
    );
    write(
        root,
        "packages/b/src/index.test.ts",
        "import { b } from './index';\nexport const t = b;\n",
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn commit_edit(root: &Path, path: &str, content: &str) {
    write(root, path, content);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "edit"]);
}

fn affected(root: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--base", "baseline"])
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

fn selected(envelope: &serde_json::Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().expect("path is a string").to_string())
        .collect()
}

fn selected_tests(envelope: &serde_json::Value) -> Vec<String> {
    selected(envelope)
        .into_iter()
        .filter(|path| path.ends_with(".test.ts"))
        .collect()
}

fn deopts(envelope: &serde_json::Value) -> &Vec<serde_json::Value> {
    envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array")
}

#[test]
fn package_json_cli_root_scripts_change_deopts_the_workspace_and_names_the_field() {
    let dir = repo();
    let changed = ROOT_JSON.replace(
        r#""test":"vitest""#,
        r#""test":"vitest run","lint":"eslint .""#,
    );
    commit_edit(dir.path(), "package.json", &changed);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "workspace");
    assert_eq!(records[0]["path"], "package.json");
    assert_eq!(records[0]["reason"], "package.json field scripts changed");
    assert_eq!(selected_tests(&envelope).len(), 4, "{envelope:#}");
}

#[test]
fn package_json_cli_dependency_version_change_selects_only_its_importers() {
    let dir = repo();
    let changed = A_JSON.replace("4.17.20", "4.17.21");
    commit_edit(dir.path(), "packages/a/package.json", &changed);

    let envelope = affected(dir.path());

    assert_eq!(
        selected_tests(&envelope),
        vec!["packages/a/src/lodash.test.ts".to_string()],
        "{envelope:#}"
    );
    assert!(
        !selected(&envelope)
            .iter()
            .any(|p| p.starts_with("packages/b/")),
        "{envelope:#}"
    );
    assert!(deopts(&envelope).is_empty(), "{envelope:#}");
    assert_eq!(
        envelope["data"]["changedPackages"],
        serde_json::json!(["lodash"])
    );
}

#[test]
fn package_json_cli_workspace_dependency_edit_selects_the_package_files() {
    let dir = repo();
    let linked = A_JSON.replace(
        r#""dependencies":{"lodash":"4.17.20"}"#,
        r#""dependencies":{"lodash":"4.17.20","@demo/b":"workspace:^1.0.0"}"#,
    );
    commit_edit(dir.path(), "packages/a/package.json", &linked);
    git(dir.path(), &["tag", "-f", "baseline"]);
    let changed = linked.replace("workspace:^1.0.0", "workspace:*");
    commit_edit(dir.path(), "packages/a/package.json", &changed);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "package:packages/a");
    assert_eq!(records[0]["path"], "packages/a/package.json");
    assert_eq!(
        records[0]["reason"],
        "package.json dependency @demo/b is a workspace link"
    );
    assert_eq!(envelope["data"]["changedPackages"], serde_json::json!([]));
    let tests = selected_tests(&envelope);
    assert!(
        tests.iter().any(|p| p == "packages/a/src/index.test.ts"),
        "{envelope:#}"
    );
    assert!(
        tests.iter().any(|p| p == "packages/a/src/lodash.test.ts"),
        "{envelope:#}"
    );
    assert!(
        !tests.iter().any(|p| p.starts_with("packages/b/")),
        "{envelope:#}"
    );
}

#[test]
fn package_json_cli_exports_change_keeps_the_package_deopt_and_names_the_field() {
    let dir = repo();
    let changed = A_JSON.replace("./src/index.ts", "./src/main.ts");
    commit_edit(dir.path(), "packages/a/package.json", &changed);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "package:packages/a");
    assert_eq!(records[0]["path"], "packages/a/package.json");
    assert_eq!(records[0]["reason"], "package.json field exports changed");
    let tests = selected_tests(&envelope);
    assert!(
        tests.iter().any(|p| p == "packages/a/src/index.test.ts"),
        "{envelope:#}"
    );
    assert!(
        tests.iter().any(|p| p == "packages/a/src/lodash.test.ts"),
        "{envelope:#}"
    );
    assert!(
        !tests.iter().any(|p| p.starts_with("packages/b/")),
        "{envelope:#}"
    );
}

#[test]
fn package_json_cli_side_effects_change_deopts_the_package_and_names_the_field() {
    let dir = repo();
    let changed = A_JSON.replace(
        "\"version\":\"1.0.0\"",
        "\"version\":\"1.0.0\",\"sideEffects\":false",
    );
    commit_edit(dir.path(), "packages/a/package.json", &changed);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "package:packages/a");
    assert_eq!(records[0]["path"], "packages/a/package.json");
    assert_eq!(
        records[0]["reason"],
        "package.json field sideEffects changed"
    );
    let tests = selected_tests(&envelope);
    assert!(
        tests.iter().any(|p| p == "packages/a/src/index.test.ts"),
        "{envelope:#}"
    );
    assert!(
        !tests.iter().any(|p| p.starts_with("packages/b/")),
        "{envelope:#}"
    );
}

#[test]
fn package_json_cli_root_workspaces_change_keeps_the_workspace_deopt() {
    let dir = repo();
    let changed = ROOT_JSON.replace("packages/*", "packages/a");
    commit_edit(dir.path(), "package.json", &changed);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "workspace");
    assert_eq!(
        records[0]["reason"],
        "package.json field workspaces changed"
    );
    assert_eq!(selected_tests(&envelope).len(), 4, "{envelope:#}");
}

#[test]
fn package_json_cli_version_change_selects_nothing() {
    let dir = repo();
    commit_edit(
        dir.path(),
        "package.json",
        &ROOT_JSON.replace("1.0.0", "1.0.1"),
    );
    commit_edit(
        dir.path(),
        "packages/a/package.json",
        &A_JSON.replace("\"version\":\"1.0.0\"", "\"version\":\"2.0.0\""),
    );

    let envelope = affected(dir.path());

    assert_eq!(
        selected_tests(&envelope),
        Vec::<String>::new(),
        "{envelope:#}"
    );
    assert!(deopts(&envelope).is_empty(), "{envelope:#}");
    assert_eq!(envelope["data"]["changedPackages"], serde_json::json!([]));
}

#[test]
fn package_json_cli_invalid_json_keeps_the_package_deopt() {
    let dir = repo();
    commit_edit(dir.path(), "packages/a/package.json", "{ \"name\": ");

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["reason"], "failed to parse package.json");
    assert_eq!(records[0]["scope"], "package:packages/a");
    let tests = selected_tests(&envelope);
    assert!(
        tests.iter().any(|p| p == "packages/a/src/index.test.ts"),
        "{envelope:#}"
    );
    assert!(
        !tests.iter().any(|p| p.starts_with("packages/b/")),
        "{envelope:#}"
    );
}

#[test]
fn package_json_cli_deleted_file_keeps_the_package_deopt() {
    let dir = repo();
    std::fs::remove_file(dir.path().join("packages/a/package.json")).unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "delete"]);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "package:packages/a");
}
