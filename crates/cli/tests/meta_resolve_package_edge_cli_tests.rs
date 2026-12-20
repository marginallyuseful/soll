use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const ENVIRONMENT: &str = "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {}\n    packageManagerDependencies:\n      pnpm:\n        specifier: 12.4.0\n        version: 12.4.0\n\npackages:\n\n  pnpm@12.4.0:\n    resolution: {integrity: sha512-pnpm==}\n    hasBin: true\n\nsnapshots:\n\n  pnpm@12.4.0: {}\n\n";
const PACKAGES: [&str; 3] = ["ext-pkg", "@scope/ext-pkg", "other-pkg"];
const TEST_SOURCE: &str = "import { load } from './scaffold';\nexport const t = load;\n";
const PLAIN_SOURCE: &str = "export const plain = 1;\n";
const PLAIN_TEST: &str = "import { plain } from './plain';\nexport const t = plain;\n";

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

fn lockfile(bumped: Option<&str>) -> String {
    let version = |name: &str| {
        if bumped == Some(name) {
            "1.1.0"
        } else {
            "1.0.0"
        }
    };
    let mut dependencies = String::new();
    let mut packages = String::new();
    let mut snapshots = String::new();
    for name in PACKAGES {
        let version = version(name);
        dependencies.push_str(&format!(
            "      '{name}':\n        specifier: ^1.0.0\n        version: {version}\n"
        ));
        packages.push_str(&format!(
            "  '{name}@{version}':\n    resolution: {{integrity: sha512-{version}==}}\n"
        ));
        snapshots.push_str(&format!("  '{name}@{version}': {{}}\n"));
    }
    format!(
        "{ENVIRONMENT}---\nlockfileVersion: '9.0'\n\nimporters:\n\n  packages/app:\n    dependencies:\n{dependencies}\npackages:\n\n{packages}\nsnapshots:\n\n{snapshots}"
    )
}

fn repo(scaffold_source: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write(
        root,
        "package.json",
        "{\"name\":\"demo-root\",\"private\":true}\n",
    );
    write(root, "pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n");
    write(root, "pnpm-lock.yaml", &lockfile(None));
    write(
        root,
        "packages/app/package.json",
        "{\"name\":\"@demo/app\",\"version\":\"1.0.0\",\"dependencies\":{\"ext-pkg\":\"^1.0.0\",\"@scope/ext-pkg\":\"^1.0.0\",\"other-pkg\":\"^1.0.0\"}}\n",
    );
    write(root, "packages/app/src/scaffold.ts", scaffold_source);
    write(root, "packages/app/src/scaffold.test.ts", TEST_SOURCE);
    write(root, "packages/app/src/plain.ts", PLAIN_SOURCE);
    write(root, "packages/app/src/plain.test.ts", PLAIN_TEST);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn affected_after_bump(
    scaffold_source: &str,
    bumped: &str,
) -> (BTreeSet<String>, serde_json::Value) {
    let dir = repo(scaffold_source);
    write(dir.path(), "pnpm-lock.yaml", &lockfile(Some(bumped)));
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "change lockfile"]);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--base", "baseline"])
        .current_dir(dir.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let selected = envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().expect("path is a string").to_string())
        .filter(|path| path.ends_with(".ts"))
        .collect();
    (selected, envelope)
}

fn scaffold_files() -> BTreeSet<String> {
    [
        "packages/app/src/scaffold.test.ts",
        "packages/app/src/scaffold.ts",
    ]
    .iter()
    .map(|p| p.to_string())
    .collect()
}

fn assert_selects_scaffold(source: &str, bumped: &str) {
    let (selected, envelope) = affected_after_bump(source, bumped);
    assert_eq!(selected, scaffold_files(), "{envelope:#}");
    assert!(
        envelope["data"]["deopts"].as_array().unwrap().is_empty(),
        "{envelope:#}"
    );
    assert_eq!(
        envelope["data"]["changedPackages"],
        serde_json::json!([bumped]),
        "{envelope:#}"
    );
}

fn assert_selects_nothing(source: &str, bumped: &str) {
    let (selected, envelope) = affected_after_bump(source, bumped);
    assert!(selected.is_empty(), "{selected:?}\n{envelope:#}");
    assert!(
        envelope["data"]["deopts"].as_array().unwrap().is_empty(),
        "{envelope:#}"
    );
}

#[test]
fn import_meta_resolve_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (path: string) => new URL(import.meta.resolve(`ext-pkg/assets${path}`));\n",
        "ext-pkg",
    );
}

#[test]
fn import_meta_resolve_scoped_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (path: string) => new URL(import.meta.resolve(`@scope/ext-pkg/assets${path}`));\n",
        "@scope/ext-pkg",
    );
}

#[test]
fn dynamic_import_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (name: string) => import(`ext-pkg/sub/${name}.js`);\n",
        "ext-pkg",
    );
}

#[test]
fn dynamic_import_scoped_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (name: string) => import(`@scope/ext-pkg/sub/${name}.js`);\n",
        "@scope/ext-pkg",
    );
}

#[test]
fn require_resolve_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (x: string) => require.resolve(`ext-pkg/${x}`);\n",
        "ext-pkg",
    );
}

#[test]
fn require_resolve_scoped_template_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = (x: string) => require.resolve(`@scope/ext-pkg/${x}`);\n",
        "@scope/ext-pkg",
    );
}

#[test]
fn import_meta_resolve_string_literal_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = () => import.meta.resolve('ext-pkg/package.json');\n",
        "ext-pkg",
    );
}

#[test]
fn require_resolve_string_literal_selects_the_test_when_its_package_changes() {
    assert_selects_scaffold(
        "export const load = () => require.resolve('ext-pkg/package.json');\n",
        "ext-pkg",
    );
}

#[test]
fn template_without_a_static_package_prefix_adds_no_package_edge() {
    assert_selects_nothing(
        "export const load = (base: string, x: string) => import(`${base}/x.js`);\nexport const meta = (base: string) => import.meta.resolve(`${base}/y.js`);\nexport const req = (base: string) => require.resolve(`${base}/z.js`);\n",
        "ext-pkg",
    );
}

#[test]
fn template_with_a_package_prefix_ignores_a_change_of_another_package() {
    assert_selects_nothing(
        "export const load = (path: string) => new URL(import.meta.resolve(`ext-pkg/assets${path}`));\n",
        "other-pkg",
    );
}
