use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const IMPORTER: &str = "src/a.ts";
const WORKSPACE_ENTRY: &str = "packages/p1/index.ts";
const IMPORTER_OF_B: &str =
    "import { b } from './b';\nimport { p1 } from '@fx/p1';\nexport const a = b + p1;\n";
const IMPORTER_OF_C: &str =
    "import { b } from './c';\nimport { p1 } from '@fx/p1';\nexport const a = b + p1 + 100;\n";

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

fn import_targets(root: &Path) -> Vec<String> {
    let envelope = run_soll(root, &["inspect", IMPORTER]);
    let mut targets: Vec<String> = envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == IMPORTER && !edge["rawSpecifier"].is_null())
        .map(|edge| edge["to"].as_str().unwrap().to_string())
        .collect();
    targets.sort();
    targets
}

fn affected_by(root: &Path, changed: &str) -> Vec<String> {
    let envelope = run_soll(root, &["affected", "--changed", changed]);
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect();
    paths.sort();
    paths
}

fn committed_repository_with_a_warm_cache() -> TempDir {
    let repository = TempDir::new().unwrap();
    let root = repository.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["config", "user.name", "fixture"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write_file(
        root,
        "soll.toml",
        "[resolve]\nfile-relative = true\nworkspaces = true\npackage-manager = false\n",
    );
    write_file(
        root,
        "package.json",
        r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"] }"#,
    );
    write_file(
        root,
        "packages/p1/package.json",
        r#"{ "name": "@fx/p1", "main": "index.ts" }"#,
    );
    write_file(root, WORKSPACE_ENTRY, "export const p1 = 1;\n");
    write_file(root, IMPORTER, IMPORTER_OF_B);
    write_file(root, "src/b.ts", "export const b = 1;\n");
    write_file(root, "src/c.ts", "export const b = 2;\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "initial"]);
    assert_eq!(import_targets(root), vec![WORKSPACE_ENTRY, "src/b.ts"]);
    assert_eq!(import_targets(root), vec![WORKSPACE_ENTRY, "src/b.ts"]);
    repository
}

#[test]
fn uncommitted_edit_control_a_committed_import_edit_gives_the_new_edge() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(root, IMPORTER, IMPORTER_OF_C);
    git(root, &["commit", "-am", "import c"]);

    assert_eq!(import_targets(root), vec![WORKSPACE_ENTRY, "src/c.ts"]);
    assert_eq!(affected_by(root, "src/c.ts"), vec![IMPORTER, "src/c.ts"]);
}

#[test]
#[ignore = "dirty tracked files are read from HEAD: https://github.com/marginallyuseful/soll/issues/177"]
fn uncommitted_edit_of_an_import_gives_the_edge_of_the_working_tree() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(root, IMPORTER, IMPORTER_OF_C);

    assert_eq!(import_targets(root), vec![WORKSPACE_ENTRY, "src/c.ts"]);
    assert_eq!(affected_by(root, "src/c.ts"), vec![IMPORTER, "src/c.ts"]);
}

#[test]
#[ignore = "dirty tracked files are read from HEAD: https://github.com/marginallyuseful/soll/issues/177"]
fn uncommitted_edit_of_package_json_gives_the_workspace_packages_of_the_working_tree() {
    let repository = committed_repository_with_a_warm_cache();
    let root = repository.path();
    write_file(
        root,
        "package.json",
        r#"{ "name": "fixture", "private": true, "workspaces": [] }"#,
    );

    assert_eq!(import_targets(root), vec!["src/b.ts"]);
    assert_eq!(affected_by(root, WORKSPACE_ENTRY), vec![WORKSPACE_ENTRY]);
}
