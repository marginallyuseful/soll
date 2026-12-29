use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const SOURCE: &str = "export const value = 1;\n";
const DECLARATION: &str = "export declare const value: number;\n";

fn importer(specifier: &str) -> String {
    format!("import {{ value }} from \"{specifier}\";\n\nexport const values = [value];\n")
}

fn fixture_files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = vec![
        (
            "package.json".into(),
            r#"{ "name": "fixture", "private": true }"#.into(),
        ),
        (
            "tsconfig.json".into(),
            r#"{ "compilerOptions": {} }"#.into(),
        ),
        ("src/a.d.ts".into(), DECLARATION.into()),
        ("src/a.js".into(), SOURCE.into()),
        ("src/b.d.mts".into(), DECLARATION.into()),
        ("src/b.mjs".into(), SOURCE.into()),
        ("src/c.d.cts".into(), DECLARATION.into()),
        ("src/c.cjs".into(), SOURCE.into()),
        ("src/d.d.ts".into(), DECLARATION.into()),
        ("src/d.js".into(), SOURCE.into()),
        ("src/lonely.d.ts".into(), DECLARATION.into()),
        ("src/other.js".into(), SOURCE.into()),
        ("src/plain.ts".into(), SOURCE.into()),
        ("src/plain.js".into(), SOURCE.into()),
    ];
    for (test, specifier) in [
        ("test/a.test.ts", "../src/a"),
        ("test/b.test.ts", "../src/b.mjs"),
        ("test/c.test.ts", "../src/c.cjs"),
        ("test/d.test.ts", "../src/d.js"),
        ("test/lonely.test.ts", "../src/lonely"),
        ("test/plain.test.ts", "../src/plain"),
    ] {
        files.push((test.into(), importer(specifier)));
    }
    files
}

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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in fixture_files() {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn selected(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {stdout}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn assert_selects(changed: &str, reader: &str) {
    let repository = repository();
    let files = selected(repository.path(), changed);
    assert!(
        files.contains(reader),
        "{changed} does not select {reader}; selected: {files:?}"
    );
}

fn assert_does_not_select(changed: &str, reader: &str) {
    let repository = repository();
    let files = selected(repository.path(), changed);
    assert!(
        !files.contains(reader),
        "{changed} selects {reader}; selected: {files:?}"
    );
}

#[test]
fn extensionless_import_of_declaration_selects_on_runtime_change() {
    assert_selects("src/a.js", "test/a.test.ts");
}

#[test]
fn mjs_import_of_declaration_selects_on_runtime_change() {
    assert_selects("src/b.mjs", "test/b.test.ts");
}

#[test]
fn cjs_import_of_declaration_selects_on_runtime_change() {
    assert_selects("src/c.cjs", "test/c.test.ts");
}

#[test]
fn js_import_of_declaration_selects_on_runtime_change() {
    assert_selects("src/d.js", "test/d.test.ts");
}

#[test]
fn declaration_change_still_selects_the_importer() {
    for (changed, reader) in [
        ("src/a.d.ts", "test/a.test.ts"),
        ("src/b.d.mts", "test/b.test.ts"),
        ("src/c.d.cts", "test/c.test.ts"),
        ("src/d.d.ts", "test/d.test.ts"),
    ] {
        assert_selects(changed, reader);
    }
}

#[test]
fn declaration_without_runtime_sibling_adds_no_edge() {
    assert_selects("src/lonely.d.ts", "test/lonely.test.ts");
    assert_does_not_select("src/other.js", "test/lonely.test.ts");
}

#[test]
fn plain_typescript_import_selects_on_sibling_js_change() {
    assert_selects("src/plain.js", "test/plain.test.ts");
    assert_selects("src/plain.ts", "test/plain.test.ts");
}
