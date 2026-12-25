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

const LIB_INLINE: &str = "pub mod a {\n    pub mod b;\n}\npub use a::b::*;\n";
const LIB_USES_FOO: &str = "pub mod foo;\npub use foo::*;\n";
const FOO_INLINE: &str = "pub mod a {\n    pub mod b;\n}\npub use a::b::*;\n";
const FOO_INLINE_WITH_PATH: &str =
    "pub mod a {\n    #[path = \"x.rs\"]\n    pub mod b;\n}\npub use a::b::*;\n";

#[test]
fn rust_inline_mod_of_the_crate_root_declares_a_file_module_in_its_folder() {
    let repo = crate_with(&[("lib.rs", LIB_INLINE), ("a/b.rs", THING), ("b.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/b.rs");

    assert_eq!(selected, selected_with_dependents(&["a/b.rs", "lib.rs"]));
}

#[test]
fn rust_inline_mod_of_the_crate_root_declares_a_mod_rs_module_in_its_folder() {
    let repo = crate_with(&[("lib.rs", LIB_INLINE), ("a/b/mod.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/b/mod.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["a/b/mod.rs", "lib.rs"])
    );
}

#[test]
fn rust_nested_inline_mods_declare_a_file_module_in_the_nested_folder() {
    let lib = "pub mod a {\n    pub mod c {\n        pub mod b;\n    }\n}\npub use a::c::b::*;\n";
    let repo = crate_with(&[("lib.rs", lib), ("a/c/b.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/c/b.rs");

    assert_eq!(selected, selected_with_dependents(&["a/c/b.rs", "lib.rs"]));
}

#[test]
fn rust_inline_mod_of_a_non_mod_rs_file_declares_a_file_module_below_the_file_stem() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", FOO_INLINE),
        ("foo/a/b.rs", THING),
        ("a/b.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/foo/a/b.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo.rs", "foo/a/b.rs", "lib.rs"])
    );
}

#[test]
fn rust_inline_mod_of_a_mod_rs_file_declares_a_file_module_in_its_folder() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo/mod.rs", FOO_INLINE),
        ("foo/a/b.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/foo/a/b.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo/a/b.rs", "foo/mod.rs", "lib.rs"])
    );
}

#[test]
fn rust_path_attribute_inside_an_inline_mod_of_the_crate_root_resolves_in_the_inline_folder() {
    let lib = "pub mod a {\n    #[path = \"x.rs\"]\n    pub mod b;\n}\npub use a::b::*;\n";
    let repo = crate_with(&[("lib.rs", lib), ("a/x.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/x.rs");

    assert_eq!(selected, selected_with_dependents(&["a/x.rs", "lib.rs"]));
}

#[test]
fn rust_path_attribute_inside_an_inline_mod_of_a_non_mod_rs_file_resolves_below_the_file_stem() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", FOO_INLINE_WITH_PATH),
        ("foo/a/x.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/foo/a/x.rs");

    assert_eq!(
        selected,
        selected_with_dependents(&["foo.rs", "foo/a/x.rs", "lib.rs"])
    );
}

#[test]
fn rust_inline_mod_with_a_cfg_test_attribute_declares_a_file_module_in_its_folder() {
    let lib = "#[cfg(test)]\npub mod a {\n    pub mod b;\n}\npub struct Thing;\n";
    let repo = crate_with(&[("lib.rs", lib), ("a/b.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/b.rs");

    assert_eq!(selected, selected_with_dependents(&["a/b.rs", "lib.rs"]));
}

#[test]
fn rust_inline_mod_of_the_crate_root_does_not_select_a_crate_root_file_of_the_inner_name() {
    let repo = crate_with(&[("lib.rs", LIB_INLINE), ("a/b.rs", THING), ("b.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/b.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/b.rs"]));
}

#[test]
fn rust_inline_mod_of_a_non_mod_rs_file_does_not_select_the_folder_of_the_crate_root() {
    let repo = crate_with(&[
        ("lib.rs", LIB_USES_FOO),
        ("foo.rs", FOO_INLINE),
        ("foo/a/b.rs", THING),
        ("a/b.rs", THING),
    ]);

    let selected = selection(repo.path(), "crates/fixture/src/a/b.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/a/b.rs"]));
}

#[test]
fn rust_inline_mod_with_a_path_attribute_does_not_select_the_folder_of_its_name() {
    let lib = "#[path = \"zz\"]\npub mod a {\n    pub mod b;\n}\npub use a::b::*;\n";
    let repo = crate_with(&[("lib.rs", lib), ("zz/b.rs", THING), ("a/b.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/b.rs");

    assert_eq!(selected, paths(&["crates/fixture/src/a/b.rs"]));
}

const LIB_WITH_A_AND_FOO: &str = "pub mod a;\npub mod foo;\n";
const A_MOD: &str = "pub mod b;\n";
const FOO_USE_THEN_INLINE: &str = "use crate::a::b;\n\n#[cfg(test)]\nmod a {\n    mod b;\n}\n";
const FOO_INLINE_THEN_USE: &str = "#[cfg(test)]\nmod a {\n    mod b;\n}\n\nuse crate::a::b;\n";
const FOO_SUPER_USE_THEN_INLINE: &str =
    "use super::a::b;\n\n#[cfg(test)]\nmod a {\n    mod b;\n}\n";

fn assert_use_and_inline_mod_keep_their_edges(declaring_file: &str, declaring_source: &str) {
    let repo = crate_with(&[
        ("lib.rs", LIB_WITH_A_AND_FOO),
        ("a/mod.rs", A_MOD),
        ("a/b.rs", THING),
        (declaring_file, declaring_source),
        ("foo/a/b.rs", THING),
        ("b.rs", THING),
    ]);

    assert_eq!(
        selection(repo.path(), "crates/fixture/src/a/b.rs"),
        selected_with_dependents(&["a/b.rs", "a/mod.rs", declaring_file, "lib.rs"]),
        "the use path reaches a/b.rs"
    );
    assert_eq!(
        selection(repo.path(), "crates/fixture/src/foo/a/b.rs"),
        selected_with_dependents(&[declaring_file, "foo/a/b.rs", "lib.rs"]),
        "the inline mod reaches foo/a/b.rs"
    );
    assert_eq!(
        selection(repo.path(), "crates/fixture/src/b.rs"),
        paths(&["crates/fixture/src/b.rs"]),
        "the control file is not reached"
    );
}

#[test]
fn rust_use_of_a_path_before_an_inline_mod_declaring_the_same_path_keeps_both_edges() {
    assert_use_and_inline_mod_keep_their_edges("foo.rs", FOO_USE_THEN_INLINE);
}

#[test]
fn rust_use_of_a_path_after_an_inline_mod_declaring_the_same_path_keeps_both_edges() {
    assert_use_and_inline_mod_keep_their_edges("foo.rs", FOO_INLINE_THEN_USE);
}

#[test]
fn rust_super_use_of_a_path_before_an_inline_mod_declaring_the_same_path_keeps_both_edges() {
    assert_use_and_inline_mod_keep_their_edges("foo/mod.rs", FOO_SUPER_USE_THEN_INLINE);
}

const LIB_CFG_SPLIT: &str =
    "#[cfg(a)]\npub mod x;\n#[cfg(not(a))]\n#[path = \"y.rs\"]\npub mod x;\n";
const LIB_CFG_SPLIT_IN_INLINE: &str = "pub mod m {\n    #[cfg(a)]\n    pub mod x;\n    #[cfg(not(a))]\n    #[path = \"y.rs\"]\n    pub mod x;\n}\n";

fn assert_two_declarations_of_one_name_keep_their_edges(sources: &[(&str, &str)], files: &[&str]) {
    let repo = crate_with(sources);

    for file in files {
        assert_eq!(
            selection(repo.path(), &format!("crates/fixture/src/{file}")),
            selected_with_dependents(&[file, "lib.rs"]),
            "{file} keeps its edge"
        );
    }
    assert_eq!(
        selection(repo.path(), "crates/fixture/src/z.rs"),
        paths(&["crates/fixture/src/z.rs"]),
        "the control file is not reached"
    );
}

#[test]
fn rust_two_declarations_of_one_module_under_different_cfg_keep_their_edges() {
    assert_two_declarations_of_one_name_keep_their_edges(
        &[
            ("lib.rs", LIB_CFG_SPLIT),
            ("x.rs", THING),
            ("y.rs", THING),
            ("z.rs", THING),
        ],
        &["x.rs", "y.rs"],
    );
}

#[test]
fn rust_two_declarations_of_one_module_in_an_inline_mod_under_different_cfg_keep_their_edges() {
    assert_two_declarations_of_one_name_keep_their_edges(
        &[
            ("lib.rs", LIB_CFG_SPLIT_IN_INLINE),
            ("m/x.rs", THING),
            ("m/y.rs", THING),
            ("z.rs", THING),
        ],
        &["m/x.rs", "m/y.rs"],
    );
}

#[test]
fn rust_path_attribute_inside_nested_inline_mods_resolves_in_the_nested_folder() {
    let lib = "pub mod a {\n    pub mod c {\n        #[path = \"x.rs\"]\n        pub mod b;\n    }\n}\npub use a::c::b::*;\n";
    let repo = crate_with(&[("lib.rs", lib), ("a/c/x.rs", THING), ("x.rs", THING)]);

    let selected = selection(repo.path(), "crates/fixture/src/a/c/x.rs");
    let unrelated = selection(repo.path(), "crates/fixture/src/x.rs");

    assert_eq!(selected, selected_with_dependents(&["a/c/x.rs", "lib.rs"]));
    assert_eq!(unrelated, paths(&["crates/fixture/src/x.rs"]));
}
