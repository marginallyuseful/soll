use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const BASE_FILES: [(&str, &str); 9] = [
    (
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"basec\", \"appa\"]\n",
    ),
    (
        "basec/Cargo.toml",
        "[package]\nname = \"basec\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    (
        "basec/src/lib.rs",
        "pub mod util;\npub struct T;\npub trait Tr {}\n",
    ),
    (
        "basec/src/util.rs",
        "pub fn f() -> i32 {\n    1\n}\npub struct U;\npub trait Tr {}\n",
    ),
    (
        "appa/Cargo.toml",
        "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\nbasec = { path = \"../basec\" }\n",
    ),
    ("appa/src/lib.rs", "pub mod a;\npub mod helper;\n"),
    ("appa/src/helper.rs", "pub fn h() -> i32 {\n    2\n}\n"),
    ("appa/src/a.rs", "pub fn f() -> i32 {\n    3\n}\n"),
    ("appa/tests/.keep", ""),
];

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

fn workspace(overrides: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let mut files: Vec<(&str, &str)> = BASE_FILES
        .iter()
        .copied()
        .filter(|(path, _)| !overrides.iter().any(|(over, _)| over == path))
        .collect();
    files.extend_from_slice(overrides);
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

fn envelope(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn selection(root: &Path, changed: &str) -> BTreeSet<String> {
    envelope(root, &["affected", "--changed", changed])["data"]["files"]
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

fn assert_change_selects(overrides: &[(&str, &str)], changed: &str, selected_file: &str) {
    let repo = workspace(overrides);
    let selected = selection(repo.path(), changed);
    assert!(
        selected.contains(selected_file),
        "change of {changed} must select {selected_file}, selected: {selected:?}"
    );
}

#[test]
fn rust_item_use_of_a_crate_module_in_a_file_module_selects_it_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_g;\n",
            ),
            (
                "appa/src/unit_g.rs",
                "use crate::helper::h;\n\n#[test]\nfn t() {\n    assert_eq!(h(), 2);\n}\n",
            ),
        ],
        "appa/src/helper.rs",
        "appa/src/unit_g.rs",
    );
}

#[test]
fn rust_item_use_in_a_use_list_selects_the_file_for_a_change_of_each_module() {
    let overrides = [
        ("appa/src/lib.rs", "pub mod a;\npub mod helper;\nmod unit_i;\n"),
        (
            "appa/src/unit_i.rs",
            "use crate::{a::f, helper::h};\n\n#[test]\nfn t() {\n    assert_eq!(h() + f(), 5);\n}\n",
        ),
    ];
    assert_change_selects(&overrides, "appa/src/helper.rs", "appa/src/unit_i.rs");
    assert_change_selects(&overrides, "appa/src/a.rs", "appa/src/unit_i.rs");
}

#[test]
fn rust_item_use_in_a_test_module_file_selects_it_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_f;\n",
            ),
            ("appa/src/unit_f/mod.rs", "#[cfg(test)]\nmod tests;\n"),
            (
                "appa/src/unit_f/tests.rs",
                "use crate::helper::h;\n\n#[test]\nfn t() {\n    assert_eq!(h(), 2);\n}\n",
            ),
        ],
        "appa/src/helper.rs",
        "appa/src/unit_f/tests.rs",
    );
}

#[test]
fn rust_item_use_through_super_in_a_sibling_module_selects_it_for_a_change_of_the_sibling() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_p;\n",
            ),
            ("appa/src/unit_p/mod.rs", "mod child;\nmod sib;\n"),
            (
                "appa/src/unit_p/child.rs",
                "use super::sib::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
            ),
            ("appa/src/unit_p/sib.rs", "pub fn f() -> i32 {\n    1\n}\n"),
        ],
        "appa/src/unit_p/sib.rs",
        "appa/src/unit_p/child.rs",
    );
}

#[test]
fn rust_item_use_of_a_re_exported_item_in_a_pub_use_chain_selects_the_test_for_a_change_of_the_source(
) {
    assert_change_selects(
        &[
            (
                "basec/src/lib.rs",
                "pub mod chain;\npub mod util;\npub use chain::f;\n",
            ),
            ("basec/src/chain.rs", "pub use crate::util::f;\n"),
            (
                "appa/tests/t.rs",
                "#[test]\nfn t() {\n    assert_eq!(basec::f(), 1);\n}\n",
            ),
            (
                "appa/tests/use_item.rs",
                "use basec::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
            ),
        ],
        "basec/src/util.rs",
        "appa/tests/use_item.rs",
    );
}
