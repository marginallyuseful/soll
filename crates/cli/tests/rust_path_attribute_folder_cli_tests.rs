use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const THING_TEST: &str =
    "use fixture::Thing;\n\n#[test]\nfn thing_exists() {\n    let _ = Thing;\n}\n";
const THING: &str = "pub struct Thing;\n";

fn crate_with(sources: &[(&str, &str)]) -> TempDir {
    let mut files = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            PACKAGE_MANIFEST.to_string(),
        ),
        (
            "crates/fixture/tests/thing_test.rs".to_string(),
            THING_TEST.to_string(),
        ),
    ];
    for (path, content) in sources {
        files.push((format!("crates/fixture/src/{path}"), content.to_string()));
    }
    committed(&files)
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn committed(files: &[(String, String)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn selection(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| {
            file["path"]
                .as_str()
                .expect("path must be a string")
                .to_string()
        })
        .collect()
}

fn paths(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|path| path.to_string()).collect()
}

fn selected_with_dependents(files: &[&str]) -> BTreeSet<String> {
    let mut selected: BTreeSet<String> = files
        .iter()
        .map(|file| format!("crates/fixture/src/{file}"))
        .collect();
    selected.insert("crates/fixture/tests/thing_test.rs".to_string());
    selected
}

const LIB_USES_FOO: &str = "pub mod foo;\npub use foo::*;\n";
const FOO_PATH_X: &str = "#[path = \"x.rs\"]\npub mod b;\npub use b::*;\n";

#[test]
fn rust_path_attribute_in_a_non_mod_rs_file_resolves_from_the_folder_of_the_file() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", FOO_PATH_X),
        ("x.rs", THING),
        ("foo/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo.rs", "lib.rs", "x.rs"])
    );
}

#[test]
fn rust_path_attribute_with_a_folder_in_a_non_mod_rs_file_resolves_from_the_folder_of_the_file() {
    let foo = "#[path = \"sub/x.rs\"]\npub mod b;\npub use b::*;\n";
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", foo),
        ("sub/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/sub/x.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo.rs", "lib.rs", "sub/x.rs"])
    );
}

#[test]
fn rust_path_attribute_with_a_parent_folder_in_a_non_mod_rs_file_resolves_from_the_folder_of_the_file(
) {
    let foo = "#[path = \"../x.rs\"]\npub mod b;\npub use b::*;\n";
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", foo),
        ("../x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/x.rs");

    assert_eq!(
        selected,
        paths(&[
            "crates/fixture/src/foo.rs",
            "crates/fixture/src/lib.rs",
            "crates/fixture/tests/thing_test.rs",
            "crates/fixture/x.rs",
        ])
    );
}

#[test]
fn rust_path_attribute_in_a_nested_non_mod_rs_file_resolves_from_the_folder_of_the_file() {
    let repo = crate_with(&[
        ("lib.rs", "pub mod a;\npub use a::*;\n"),
        ("a.rs", "pub mod b;\npub use b::*;\n"),
        ("a/b.rs", "#[path = \"x.rs\"]\npub mod c;\npub use c::*;\n"),
        ("a/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/a/x.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["a.rs", "a/b.rs", "a/x.rs", "lib.rs"])
    );
}

#[test]
fn rust_path_attribute_in_a_mod_rs_file_resolves_from_the_folder_of_the_file() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo/mod.rs", FOO_PATH_X),
        ("foo/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/foo/x.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo/mod.rs", "foo/x.rs", "lib.rs"])
    );
}

#[test]
fn rust_path_attribute_in_the_crate_root_resolves_from_the_folder_of_the_file() {
    let repo = crate_with(&[("lib.rs", FOO_PATH_X), ("x.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, selected_with_dependents(&["lib.rs", "x.rs"]));
}

#[test]
fn rust_path_attribute_in_a_non_mod_rs_file_does_not_select_the_folder_of_the_module() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", FOO_PATH_X),
        ("x.rs", THING),
        ("foo/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/foo/x.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/foo/x.rs"]));
}

#[test]
fn rust_cfg_pair_with_a_path_attribute_in_a_non_mod_rs_file_resolves_from_the_folder_of_the_file() {
    let a = "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n";
    let repo = crate_with(&[
        ("lib.rs", "pub mod a;\npub use a::*;\n"),
        ("a.rs", a),
        ("a/imp.rs", THING),
        ("win.rs", THING),
        ("a/win.rs", THING),
    ]);

    let path_file = selection(repo.path(), "crates/fixture/src/win.rs");
    let plain_file = selection(repo.path(), "crates/fixture/src/a/imp.rs");
    let control = selection(repo.path(), "crates/fixture/src/a/win.rs");

    assert_eq!(
        path_file,
        selected_with_dependents(&["a.rs", "lib.rs", "win.rs"])
    );
    assert_eq!(
        plain_file,
        selected_with_dependents(&["a.rs", "lib.rs", "a/imp.rs"])
    );
    assert_eq!(control, paths(&["crates/fixture/src/a/win.rs"]));
}

const LIB_PATH_OTHER_X: &str = "pub struct Thing;\n#[path = \"other/x.rs\"]\nmod p;\n";
const X_WITH_SUB: &str = "mod sub;\n\npub fn f() -> i32 {\n    3\n}\n";

#[test]
fn rust_super_use_in_a_child_of_a_path_attribute_file_selects_the_child_for_a_change_of_that_file()
{
    let repo = crate_with(&[
        ("lib.rs", LIB_PATH_OTHER_X),
        ("other/x.rs", X_WITH_SUB),
        (
            "other/sub.rs",
            "use super::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n",
        ),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/other/x.rs");

    assert!(
        selected.contains("crates/fixture/src/other/sub.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_super_use_in_a_child_of_a_path_attribute_file_does_not_select_a_redirected_child() {
    let repo = crate_with(&[
        ("lib.rs", LIB_PATH_OTHER_X),
        (
            "other/x.rs",
            "#[path = \"elsewhere.rs\"]\nmod sub;\n\npub fn f() -> i32 {\n    3\n}\n",
        ),
        ("other/elsewhere.rs", "pub fn g() {}\n"),
        (
            "other/sub.rs",
            "use super::f;\n\npub fn h() -> i32 {\n    f()\n}\n",
        ),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/other/x.rs");

    assert!(
        !selected.contains("crates/fixture/src/other/sub.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_super_use_in_a_child_of_a_regular_file_module_keeps_the_edge_of_main() {
    let child = "use super::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n";
    let glob_child = "use super::*;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n";
    let repo = crate_with(&[
        (
            "lib.rs",
            "pub struct Thing;\nmod reg;\n#[path = \"other/x.rs\"]\nmod p;\n",
        ),
        ("reg.rs", X_WITH_SUB),
        ("reg/sub.rs", glob_child),
        ("other/x.rs", X_WITH_SUB),
        ("other/sub.rs", child),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/reg.rs");

    assert!(
        selected.contains("crates/fixture/src/reg/sub.rs"),
        "selected: {selected:?}"
    );
    assert!(
        !selected.contains("crates/fixture/src/other/sub.rs"),
        "selected: {selected:?}"
    );
}
