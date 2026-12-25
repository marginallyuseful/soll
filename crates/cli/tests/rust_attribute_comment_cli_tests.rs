use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const THING_TEST: &str =
    "use fixture::Thing;\n\n#[test]\nfn thing_exists() {\n    let _ = Thing;\n}\n";

fn crate_with_lib(lib: &str, modules: &[&str]) -> TempDir {
    let mut files = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            PACKAGE_MANIFEST.to_string(),
        ),
        ("crates/fixture/src/lib.rs".to_string(), lib.to_string()),
        (
            "crates/fixture/tests/thing_test.rs".to_string(),
            THING_TEST.to_string(),
        ),
    ];
    for module in modules {
        files.push((
            format!("crates/fixture/src/{module}"),
            "pub struct Thing;\nmacro_rules! mac {\n    () => {};\n}\n".to_string(),
        ));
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

fn module_and_dependents(module: &str) -> BTreeSet<String> {
    paths(&[
        "crates/fixture/src/lib.rs",
        &format!("crates/fixture/src/{module}"),
        "crates/fixture/tests/thing_test.rs",
    ])
}

const PATH_DOC_COMMENT_MOD: &str = "#[path = \"x.rs\"]\n/// Doc.\npub mod foo;\npub use foo::*;\n";

#[test]
fn rust_path_attribute_before_a_doc_comment_keeps_the_edge_to_the_path_file() {
    let repo = crate_with_lib(PATH_DOC_COMMENT_MOD, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, module_and_dependents("x.rs"));
}

#[test]
fn rust_path_attribute_before_a_line_comment_keeps_the_edge_to_the_path_file() {
    let lib = "#[path = \"x.rs\"]\n// Note.\npub mod foo;\npub use foo::*;\n";
    let repo = crate_with_lib(lib, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, module_and_dependents("x.rs"));
}

#[test]
fn rust_path_attribute_before_a_block_comment_keeps_the_edge_to_the_path_file() {
    let lib = "#[path = \"x.rs\"]\n/* Note. */\npub mod foo;\npub use foo::*;\n";
    let repo = crate_with_lib(lib, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, module_and_dependents("x.rs"));
}

#[test]
fn rust_path_attribute_before_a_block_doc_comment_keeps_the_edge_to_the_path_file() {
    let lib = "#[path = \"x.rs\"]\n/** Doc. */\npub mod foo;\npub use foo::*;\n";
    let repo = crate_with_lib(lib, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, module_and_dependents("x.rs"));
}

#[test]
fn rust_path_attribute_before_a_comment_and_a_cfg_attribute_keeps_the_edge_to_the_path_file() {
    let lib =
        "/// Doc.\n#[path = \"x.rs\"]\n// Note.\n#[cfg(all())]\npub mod foo;\npub use foo::*;\n";
    let repo = crate_with_lib(lib, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, module_and_dependents("x.rs"));
}

#[test]
fn rust_macro_use_attribute_before_a_doc_comment_keeps_the_edge_to_the_module_file() {
    let lib = "#[macro_use]\n/// Doc.\npub mod m;\npub use m::*;\n";
    let repo = crate_with_lib(lib, &["m.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/m.rs");

    assert_eq!(selected, module_and_dependents("m.rs"));
}

#[test]
fn rust_cfg_attribute_before_a_line_comment_keeps_the_edge_to_the_module_file() {
    let lib = "#[cfg(test)]\n// Note.\npub mod t;\n#[cfg(test)]\npub use t::*;\n";
    let repo = crate_with_lib(lib, &["t.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/t.rs");

    assert_eq!(selected, module_and_dependents("t.rs"));
}

#[test]
fn rust_path_attribute_before_a_doc_comment_does_not_select_the_file_of_the_module_name() {
    let repo = crate_with_lib(PATH_DOC_COMMENT_MOD, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/foo.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/foo.rs"]));
}

#[test]
fn rust_path_attribute_of_an_earlier_mod_does_not_apply_after_a_comment() {
    let lib = "#[path = \"x.rs\"]\nmod other;\n// Note.\npub mod foo;\npub use foo::*;\n";
    let repo = crate_with_lib(lib, &["x.rs", "foo.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/foo.rs");

    assert_eq!(selected, module_and_dependents("foo.rs"));
}

const PLAIN_THEN_PATH_MOD: &str =
    "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n";

#[test]
fn rust_cfg_alternative_mods_keep_the_edge_to_the_plain_file() {
    let repo = crate_with_lib(PLAIN_THEN_PATH_MOD, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/imp.rs");

    assert_eq!(selected, module_and_dependents("imp.rs"));
}

#[test]
fn rust_cfg_alternative_mods_keep_the_edge_to_the_path_file() {
    let repo = crate_with_lib(PLAIN_THEN_PATH_MOD, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/win.rs");

    assert_eq!(selected, module_and_dependents("win.rs"));
}

#[test]
fn rust_cfg_alternative_mods_with_a_comment_keep_the_edge_to_the_plain_file() {
    let lib = "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\n// Note.\nmod imp;\n";
    let repo = crate_with_lib(lib, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/imp.rs");

    assert_eq!(selected, module_and_dependents("imp.rs"));
}

#[test]
fn rust_cfg_alternative_mods_with_a_comment_keep_the_edge_to_the_path_file() {
    let lib = "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\n// Note.\nmod imp;\n";
    let repo = crate_with_lib(lib, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/win.rs");

    assert_eq!(selected, module_and_dependents("win.rs"));
}

#[test]
fn rust_path_mod_before_a_plain_mod_of_the_same_name_keeps_the_edge_to_the_plain_file() {
    let lib = "#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n#[cfg(unix)]\nmod imp;\n";
    let repo = crate_with_lib(lib, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/imp.rs");

    assert_eq!(selected, module_and_dependents("imp.rs"));
}

#[test]
fn rust_path_mod_before_a_plain_mod_of_the_same_name_keeps_the_edge_to_the_path_file() {
    let lib = "#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n#[cfg(unix)]\nmod imp;\n";
    let repo = crate_with_lib(lib, &["imp.rs", "win.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/win.rs");

    assert_eq!(selected, module_and_dependents("win.rs"));
}

const TWO_PATH_MODS: &str = "#[cfg(unix)]\n#[path = \"unix.rs\"]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n";

#[test]
fn rust_cfg_alternative_mods_with_two_path_attributes_keep_both_path_files() {
    let repo = crate_with_lib(TWO_PATH_MODS, &["unix.rs", "win.rs", "imp.rs"]);

    for file in ["unix.rs", "win.rs"] {
        let selected = selection(repo.path(), &format!("crates/fixture/src/{file}"));

        assert_eq!(selected, module_and_dependents(file), "{file}");
    }
}

#[test]
fn rust_cfg_alternative_mods_with_two_path_attributes_do_not_select_the_file_of_the_module_name() {
    let repo = crate_with_lib(TWO_PATH_MODS, &["unix.rs", "win.rs", "imp.rs"]);

    let selected = selection(repo.path(), "crates/fixture/src/imp.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/imp.rs"]));
}
