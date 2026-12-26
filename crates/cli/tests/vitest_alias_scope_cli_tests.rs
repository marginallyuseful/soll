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

fn build_repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn repository() -> &'static Path {
    static REPOSITORY: OnceLock<TempDir> = OnceLock::new();
    REPOSITORY.get_or_init(|| build_repository(FILES)).path()
}

fn selected_in(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(root)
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
        .filter(|path| path.contains(".test.") || path.contains(".spec."))
        .map(str::to_owned)
        .collect()
}

fn selected(changed: &str) -> BTreeSet<String> {
    selected_in(repository(), changed)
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

const BASE_FILES: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{ "name": "root", "private": true, "workspaces": ["p/*"], "devDependencies": { "vitest": "^2.0.0" } }"#,
    ),
    (
        "vitest.config.ts",
        "export default { test: {}, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
    ),
    ("mocks/lib.js", "export const x = 1;\n"),
    (
        "p/lib/package.json",
        r#"{ "name": "lib", "main": "index.ts" }"#,
    ),
    ("p/lib/index.ts", "export const x = 1;\n"),
    ("p/k/other.js", "module.exports = { x: 1 };\n"),
    (
        "p/k/control.test.js",
        "const { x } = require('./other');\ntest('c', () => { x; });\n",
    ),
];

const REQUIRES_LIB: &str = "const { x } = require('lib');\ntest('k', () => { x; });\n";

fn assert_only_importer_follows_the_workspace_package(extra: &[(&str, &str)], importer: &str) {
    let files: Vec<(&str, &str)> = BASE_FILES.iter().chain(extra).copied().collect();
    let repository = build_repository(&files);

    let after_package = selected_in(repository.path(), "p/lib/index.ts");
    let expected: BTreeSet<String> = [importer.to_owned()].into();
    assert_eq!(
        after_package, expected,
        "p/k/control.test.js is the control"
    );
    let after_other = selected_in(repository.path(), "p/k/other.js");
    let control: BTreeSet<String> = ["p/k/control.test.js".to_owned()].into();
    assert_eq!(after_other, control);
}

#[test]
fn vitest_alias_scope_jest_key_in_package_json_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            (
                "p/j/package.json",
                r#"{ "name": "j", "dependencies": { "lib": "*" }, "jest": { "testEnvironment": "node" } }"#,
            ),
            ("p/j/j.test.js", REQUIRES_LIB),
        ],
        "p/j/j.test.js",
    );
}

#[test]
fn vitest_alias_scope_jest_test_script_without_a_config_file_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            (
                "p/s/package.json",
                r#"{ "name": "s", "dependencies": { "lib": "*" }, "scripts": { "test": "jest" } }"#,
            ),
            ("p/s/s.test.js", REQUIRES_LIB),
        ],
        "p/s/s.test.js",
    );
}

#[test]
fn vitest_alias_scope_file_outside_the_vitest_test_dir_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            (
                "vitest.config.ts",
                "export default { test: { dir: 'unit' }, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
            ),
            ("legacy/a.test.js", REQUIRES_LIB),
        ],
        "legacy/a.test.js",
    );
}

#[test]
fn vitest_alias_scope_jest_config_beside_the_vitest_config_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            ("jest.config.js", "module.exports = {};\n"),
            (
                "p/j/package.json",
                r#"{ "name": "j", "dependencies": { "lib": "*" } }"#,
            ),
            ("p/j/j.test.js", REQUIRES_LIB),
        ],
        "p/j/j.test.js",
    );
}

#[test]
fn vitest_alias_scope_playwright_spec_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            (
                "playwright.config.ts",
                "export default { testDir: 'e2e' };\n",
            ),
            (
                "e2e/a.spec.ts",
                "import { test } from '@playwright/test';\nimport { x } from 'lib';\ntest('a', async () => { x; });\n",
            ),
        ],
        "e2e/a.spec.ts",
    );
}

#[test]
fn vitest_alias_scope_node_test_module_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            (
                "p/n/package.json",
                r#"{ "name": "n", "dependencies": { "lib": "*" }, "scripts": { "test": "node --test" } }"#,
            ),
            (
                "p/n/n.test.mjs",
                "import test from 'node:test';\nimport { x } from 'lib';\ntest('n', () => { x; });\n",
            ),
        ],
        "p/n/n.test.mjs",
    );
}

#[test]
fn vitest_alias_scope_vitest_file_without_a_vitest_import_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[(
            "t/g.test.ts",
            "import { x } from 'lib';\ntest('g', () => { x; });\n",
        )],
        "t/g.test.ts",
    );
}

#[test]
fn vitest_alias_scope_closer_vitest_config_without_the_alias_keeps_the_workspace_edge() {
    assert_only_importer_follows_the_workspace_package(
        &[
            ("t/vitest.config.ts", "export default { test: {} };\n"),
            (
                "t/v.test.ts",
                "import { x } from 'lib';\nimport { test } from 'vitest';\ntest('v', () => { x; });\n",
            ),
        ],
        "t/v.test.ts",
    );
}

#[test]
fn vitest_alias_scope_vitest_file_under_the_alias_config_has_only_the_alias_edge() {
    let files: Vec<(&str, &str)> = BASE_FILES
        .iter()
        .copied()
        .chain([(
            "t/v.test.ts",
            "import { x } from 'lib';\nimport { test } from 'vitest';\ntest('v', () => { x; });\n",
        )])
        .collect();
    let repository = build_repository(&files);

    let after_package = selected_in(repository.path(), "p/lib/index.ts");
    let after_alias_target = selected_in(repository.path(), "mocks/lib.js");

    assert!(after_package.is_empty(), "{after_package:?}");
    let expected: BTreeSet<String> = ["t/v.test.ts".to_owned()].into();
    assert_eq!(after_alias_target, expected);
}

const VITEST_REQUIRES_LIB: &str =
    "import { x } from 'lib';\nimport { test } from 'vitest';\ntest('k', () => { x; });\n";

fn assert_outside_vitest_scope_keeps_the_workspace_edge(
    vitest_config: &str,
    extra: &[(&str, &str)],
) {
    let mut files = vec![
        ("vitest.config.ts", vitest_config),
        ("legacy/a.test.ts", VITEST_REQUIRES_LIB),
    ];
    files.extend_from_slice(extra);
    assert_only_importer_follows_the_workspace_package(&files, "legacy/a.test.ts");
}

#[test]
fn vitest_alias_scope_test_dir_keeps_the_workspace_edge_for_a_vitest_file_outside_it() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "export default { test: { dir: 'unit' }, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[],
    );
}

#[test]
fn vitest_alias_scope_test_root_keeps_the_workspace_edge_for_a_vitest_file_outside_it() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "export default { test: { root: 'unit' }, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[],
    );
}

#[test]
fn vitest_alias_scope_config_root_keeps_the_workspace_edge_for_a_vitest_file_outside_it() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "export default { root: 'unit', resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[],
    );
}

#[test]
fn vitest_alias_scope_cli_root_keeps_the_workspace_edge_for_a_vitest_file_outside_it() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "export default { test: {}, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[(
            "u/package.json",
            r#"{ "name": "u", "scripts": { "test": "vitest run --root unit" } }"#,
        )],
    );
}

#[test]
fn vitest_alias_scope_cli_dir_keeps_the_workspace_edge_for_a_vitest_file_outside_it() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "export default { test: {}, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[(
            "package.json",
            r#"{ "name": "root", "private": true, "workspaces": ["p/*"], "devDependencies": { "vitest": "^2.0.0" }, "scripts": { "test": "vitest --dir=unit" } }"#,
        )],
    );
}

#[test]
fn vitest_alias_scope_spread_in_the_exclude_keeps_the_workspace_edge() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "const skipped = ['legacy/**'];\nexport default { test: { exclude: ['**/node_modules/**', ...skipped] }, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[],
    );
}

#[test]
fn vitest_alias_scope_computed_test_options_keep_the_workspace_edge() {
    assert_outside_vitest_scope_keeps_the_workspace_edge(
        "const options = { include: ['unit/**/*.test.ts'] };\nexport default { test: options, resolve: { alias: { 'lib': 'mocks/lib' } } };\n",
        &[],
    );
}

#[test]
fn vitest_alias_scope_root_and_dir_control_a_file_under_the_config_still_has_only_the_alias_edge() {
    let files: Vec<(&str, &str)> = BASE_FILES
        .iter()
        .copied()
        .chain([("t/v.test.ts", VITEST_REQUIRES_LIB)])
        .collect();
    let repository = build_repository(&files);

    assert!(selected_in(repository.path(), "p/lib/index.ts").is_empty());
}
