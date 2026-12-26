use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use std::sync::OnceLock;
use tempfile::TempDir;

const FILES: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{ "name": "root", "private": true, "workspaces": ["p/*"], "devDependencies": { "vitest": "^2.0.0" } }"#,
    ),
    (
        "vitest.config.ts",
        "export default { test: {}, resolve: { alias: { 'lib': 'mocks/lib', 'tlib': 'mocks/tlib' } } };\n",
    ),
    ("mocks/lib.js", "export const x = 1;\n"),
    ("mocks/tlib.ts", "export const x = 1;\n"),
    (
        "p/lib/package.json",
        r#"{ "name": "lib", "main": "index.ts" }"#,
    ),
    ("p/lib/index.ts", "export const x = 1;\n"),
    (
        "p/tlib/package.json",
        r#"{ "name": "tlib", "main": "index.ts" }"#,
    ),
    ("p/tlib/index.ts", "export const x = 1;\n"),
    (
        "p/a/package.json",
        r#"{ "name": "a", "dependencies": { "lib": "*", "tlib": "*" }, "devDependencies": { "jest": "^29.0.0" } }"#,
    ),
    ("p/a/jest.config.js", "module.exports = {};\n"),
    (
        "p/a/a.test.js",
        "const { x } = require('lib');\ntest('a', () => { x; });\n",
    ),
    (
        "p/a/t.test.js",
        "const { x } = require('tlib');\ntest('t', () => { x; });\n",
    ),
    ("p/a/other.js", "module.exports = { x: 1 };\n"),
    (
        "p/a/b.test.js",
        "const { x } = require('./other');\ntest('b', () => { x; });\n",
    ),
    (
        "t/v.test.ts",
        "import { x } from 'lib';\nimport { test } from 'vitest';\ntest('v', () => { x; });\n",
    ),
    ("t/w.ts", "export const x = 1;\n"),
    (
        "t/w.test.ts",
        "import { x } from './w';\nimport { test } from 'vitest';\ntest('w', () => { x; });\n",
    ),
];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository() -> &'static Path {
    static REPOSITORY: OnceLock<TempDir> = OnceLock::new();
    REPOSITORY
        .get_or_init(|| {
            let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
            let root = repository.path();
            for (path, content) in FILES {
                let file = root.join(path);
                std::fs::create_dir_all(file.parent().expect("a parent directory"))
                    .expect("directories");
                std::fs::write(file, content).expect("a fixture file");
            }
            git(root, &["init", "--quiet"]);
            git(root, &["add", "--all"]);
            git(root, &["commit", "--quiet", "-m", "fixture"]);
            repository
        })
        .path()
}

fn selected(changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(repository())
        .output()
        .expect("soll runs");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .filter(|path| path.contains(".test."))
        .map(str::to_owned)
        .collect()
}

fn assert_selects_only(changed: &str, tests: &[&str]) {
    let files = selected(changed);
    let expected: BTreeSet<String> = tests.iter().map(|test| (*test).to_owned()).collect();
    assert_eq!(files, expected, "{changed}");
}

#[test]
fn vitest_alias_scope_jest_test_keeps_the_workspace_edge_for_a_javascript_alias_target() {
    assert_selects_only("p/lib/index.ts", &["p/a/a.test.js"]);
}

#[test]
fn vitest_alias_scope_jest_test_keeps_the_workspace_edge_for_a_typescript_alias_target() {
    assert_selects_only("p/tlib/index.ts", &["p/a/t.test.js"]);
}

#[test]
fn vitest_alias_scope_jest_test_keeps_the_alias_edge() {
    assert_selects_only("mocks/lib.js", &["p/a/a.test.js", "t/v.test.ts"]);
    assert_selects_only("mocks/tlib.ts", &["p/a/t.test.js"]);
}

#[test]
fn vitest_alias_scope_test_run_by_the_alias_config_has_only_the_alias_edge() {
    let files = selected("p/lib/index.ts");
    assert!(!files.contains("t/v.test.ts"), "{files:?}");
    let files = selected("mocks/lib.js");
    assert!(files.contains("t/v.test.ts"), "{files:?}");
}

#[test]
fn vitest_alias_scope_control_unrelated_tests_are_not_selected() {
    assert_selects_only("p/a/other.js", &["p/a/b.test.js"]);
    assert_selects_only("t/w.ts", &["t/w.test.ts"]);
}
