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
            r#"{ "name": "fixture", "private": true, "workspaces": ["packages/*"] }"#.into(),
        ),
        (
            "tsconfig.json".into(),
            r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@paths/*": ["src/*"], "@exact": ["src/exact.ts"], "@exactjs": ["src/exactjs.js"] } } }"#
                .into(),
        ),
        (
            "vitest.config.ts".into(),
            "export default { resolve: { alias: { '@alias': 'src' } } };\n".into(),
        ),
        ("src/viapaths.ts".into(), SOURCE.into()),
        ("src/viapaths.js".into(), SOURCE.into()),
        ("src/viaalias.ts".into(), SOURCE.into()),
        ("src/viaalias.js".into(), SOURCE.into()),
        (
            "packages/entry/package.json".into(),
            r#"{ "name": "@acme/entry", "version": "1.0.0", "main": "./src/index.js" }"#.into(),
        ),
        ("packages/entry/src/index.ts".into(), SOURCE.into()),
        ("packages/entry/src/index.js".into(), SOURCE.into()),
        (
            "packages/subpath/package.json".into(),
            r#"{ "name": "@acme/subpath", "version": "1.0.0", "exports": { "./util": "./src/util.js" } }"#
                .into(),
        ),
        ("packages/subpath/src/util.ts".into(), SOURCE.into()),
        ("packages/subpath/src/util.js".into(), SOURCE.into()),
        ("src/literal.ts".into(), SOURCE.into()),
        ("src/literal.js".into(), SOURCE.into()),
        ("src/queried.ts".into(), SOURCE.into()),
        ("src/queried.js".into(), SOURCE.into()),
        ("src/util.ts".into(), SOURCE.into()),
        ("src/util.js".into(), SOURCE.into()),
        ("src/folder/index.ts".into(), SOURCE.into()),
        ("src/folder/index.js".into(), SOURCE.into()),
        ("src/explicit.js".into(), SOURCE.into()),
        ("src/explicit/index.ts".into(), SOURCE.into()),
        ("src/comp.d.ts".into(), DECLARATION.into()),
        ("src/comp.jsx".into(), SOURCE.into()),
        ("src/typed.d.ts".into(), DECLARATION.into()),
        ("src/typed.js".into(), SOURCE.into()),
        ("src/typed.jsx".into(), SOURCE.into()),
        ("src/mixed.ts".into(), SOURCE.into()),
        ("src/mixed.js".into(), SOURCE.into()),
        ("src/typedfolder/index.ts".into(), SOURCE.into()),
        ("src/typedfolder/index.js".into(), SOURCE.into()),
        ("src/module.ts".into(), SOURCE.into()),
        ("src/module.mjs".into(), SOURCE.into()),
        ("src/named.ts".into(), SOURCE.into()),
        ("src/named.js".into(), SOURCE.into()),
        ("src/exact.ts".into(), SOURCE.into()),
        ("src/exact.js".into(), SOURCE.into()),
        ("src/exactjs.ts".into(), SOURCE.into()),
        ("src/exactjs.js".into(), SOURCE.into()),
        ("src/pinned.ts".into(), SOURCE.into()),
        ("src/pinned.js".into(), SOURCE.into()),
    ];
    for (test, specifier) in [
        ("test/literal.test.ts", "../src/literal.js"),
        ("test/queried.test.ts", "../src/queried.js?v=1"),
        ("test/util.test.js", "../src/util"),
        ("test/folder.test.js", "../src/folder"),
        ("test/explicit.test.js", "../src/explicit/index"),
        ("test/comp.test.ts", "../src/comp"),
        ("test/typed.test.ts", "../src/typed"),
        ("test/mixed.test.ts", "../src/mixed"),
        ("test/typedfolder.test.ts", "../src/typedfolder"),
        ("test/module.test.ts", "../src/module"),
        ("test/named.test.ts", "../src/named.ts"),
        ("test/viapaths.test.ts", "@paths/viapaths"),
        ("test/viaalias.test.ts", "@alias/viaalias"),
        ("test/entry.test.ts", "@acme/entry"),
        ("test/subpath.test.ts", "@acme/subpath/util"),
        ("test/exact.test.ts", "@exact"),
        ("test/exactjs.test.ts", "@exactjs"),
        ("test/pinned.test.ts", "@paths/pinned.js"),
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
fn javascript_extension_import_selects_on_change_of_the_file_on_disk() {
    assert_selects("src/literal.js", "test/literal.test.ts");
    assert_selects("src/queried.js", "test/queried.test.ts");
}

#[test]
fn javascript_extension_import_keeps_the_typescript_edge() {
    assert_selects("src/literal.ts", "test/literal.test.ts");
    assert_selects("src/queried.ts", "test/queried.test.ts");
}

#[test]
fn extensionless_import_from_javascript_selects_on_change_of_the_javascript_file() {
    assert_selects("src/util.js", "test/util.test.js");
    assert_selects("src/folder/index.js", "test/folder.test.js");
}

#[test]
fn extensionless_import_from_javascript_keeps_the_typescript_edge() {
    assert_selects("src/util.ts", "test/util.test.js");
    assert_selects("src/folder/index.ts", "test/folder.test.js");
}

#[test]
fn explicit_index_import_does_not_select_on_change_of_the_file_with_the_folder_name() {
    assert_selects("src/explicit/index.ts", "test/explicit.test.js");
    assert_does_not_select("src/explicit.js", "test/explicit.test.js");
}

#[test]
fn declaration_import_selects_on_change_of_the_jsx_file_beside_it() {
    assert_selects("src/comp.jsx", "test/comp.test.ts");
    assert_selects("src/comp.d.ts", "test/comp.test.ts");
}

#[test]
fn declaration_import_keeps_the_javascript_edge_beside_the_jsx_edge() {
    assert_selects("src/typed.js", "test/typed.test.ts");
    assert_selects("src/typed.jsx", "test/typed.test.ts");
    assert_selects("src/typed.d.ts", "test/typed.test.ts");
}

#[test]
fn extensionless_import_from_typescript_selects_on_change_of_the_javascript_file() {
    assert_selects("src/mixed.js", "test/mixed.test.ts");
    assert_selects("src/typedfolder/index.js", "test/typedfolder.test.ts");
    assert_selects("src/module.mjs", "test/module.test.ts");
}

#[test]
fn extensionless_import_from_typescript_keeps_the_typescript_edge() {
    assert_selects("src/mixed.ts", "test/mixed.test.ts");
    assert_selects("src/typedfolder/index.ts", "test/typedfolder.test.ts");
    assert_selects("src/module.ts", "test/module.test.ts");
}

#[test]
fn import_with_the_typescript_extension_does_not_select_on_change_of_the_javascript_file() {
    assert_selects("src/named.ts", "test/named.test.ts");
    assert_does_not_select("src/named.js", "test/named.test.ts");
}

#[test]
fn tsconfig_paths_import_selects_on_change_of_the_javascript_file() {
    assert_selects("src/viapaths.js", "test/viapaths.test.ts");
}

#[test]
fn vitest_alias_import_selects_on_change_of_the_javascript_file() {
    assert_selects("src/viaalias.js", "test/viaalias.test.ts");
}

#[test]
fn workspace_package_entry_selects_on_change_of_the_javascript_file() {
    assert_selects("packages/entry/src/index.js", "test/entry.test.ts");
}

#[test]
fn workspace_package_subpath_selects_on_change_of_the_javascript_file() {
    assert_selects("packages/subpath/src/util.js", "test/subpath.test.ts");
}

#[test]
fn alias_and_package_imports_keep_the_typescript_edge() {
    assert_selects("src/viapaths.ts", "test/viapaths.test.ts");
    assert_selects("src/viaalias.ts", "test/viaalias.test.ts");
    assert_selects("packages/entry/src/index.ts", "test/entry.test.ts");
    assert_selects("packages/subpath/src/util.ts", "test/subpath.test.ts");
}

#[test]
fn tsconfig_paths_import_keeps_the_edge_that_main_resolves() {
    assert_selects("src/exact.ts", "test/exact.test.ts");
    assert_selects("src/exactjs.ts", "test/exactjs.test.ts");
    assert_selects("src/pinned.ts", "test/pinned.test.ts");
}

#[test]
fn tsconfig_paths_import_selects_on_change_of_the_javascript_file_that_the_import_names() {
    assert_selects("src/exactjs.js", "test/exactjs.test.ts");
    assert_selects("src/pinned.js", "test/pinned.test.ts");
}
