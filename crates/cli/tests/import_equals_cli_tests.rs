use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let manifest = ("package.json", r#"{ "name": "acme-app", "private": true }"#);
    for (path, content) in std::iter::once(&manifest).chain(files) {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn selected(repository: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

fn assert_import_selects(target: &str, source: &str) {
    let repository = repository(&[
        (target, "export const x = 'x';\n"),
        ("y.ts", "export const y = 'y';\n"),
        ("a.test.ts", source),
    ]);

    let after_target = selected(repository.path(), target);
    assert!(
        after_target.contains("a.test.ts"),
        "a.test.ts imports {target}: {after_target:?}"
    );

    let after_sibling = selected(repository.path(), "y.ts");
    assert!(
        !after_sibling.contains("a.test.ts"),
        "a.test.ts does not import y.ts: {after_sibling:?}"
    );
}

#[test]
fn import_equals_cli_require_with_ts_extension_selects_the_importer() {
    assert_import_selects("x.ts", "import x = require('./x.ts');\nx;\n");
}

#[test]
fn import_equals_cli_require_with_js_extension_of_a_js_file_selects_the_importer() {
    assert_import_selects("x.js", "import x = require('./x.js');\nx;\n");
}

#[test]
fn import_equals_cli_require_with_js_extension_of_a_ts_file_selects_the_importer() {
    assert_import_selects("x.ts", "import x = require('./x.js');\nx;\n");
}

#[test]
fn import_equals_cli_require_without_extension_selects_the_importer() {
    assert_import_selects("x.ts", "import x = require('./x');\nx;\n");
}

#[test]
fn import_equals_cli_export_import_require_selects_the_importer() {
    assert_import_selects("x.ts", "export import x = require('./x');\nx;\n");
}

#[test]
fn import_equals_cli_static_import_still_selects_the_importer() {
    assert_import_selects("x.ts", "import x from './x';\nx;\n");
}

#[test]
fn import_equals_cli_sibling_file_does_not_select_the_importer() {
    let repository = repository(&[
        ("x.ts", "export const x = 'x';\n"),
        ("y.ts", "export const y = 'y';\n"),
        ("a.test.ts", "import x = require('./x');\nx;\n"),
    ]);

    let after = selected(repository.path(), "y.ts");
    assert!(!after.contains("a.test.ts"), "{after:?}");
}

#[test]
fn import_equals_cli_entity_name_adds_no_edge() {
    let repository = repository(&[
        ("x.ts", "export const x = 'x';\n"),
        ("Foo.ts", "export const Bar = 'bar';\n"),
        ("a.test.ts", "import x = Foo.Bar;\nx;\n"),
    ]);

    let after_x = selected(repository.path(), "x.ts");
    assert!(!after_x.contains("a.test.ts"), "{after_x:?}");
    let after_foo = selected(repository.path(), "Foo.ts");
    assert!(!after_foo.contains("a.test.ts"), "{after_foo:?}");
}
