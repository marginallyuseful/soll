use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const UNIT: &str = "wrap! {\n    use crate::{hub::{L, R}, Root};\n}\n\n#[test]\nfn t() {}\n";
const UNIT_WITHOUT_ROOT: &str = "wrap! {\n    use crate::{hub::{L, R}};\n}\n\n#[test]\nfn t() {}\n";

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

fn repo_of(files: &[(&str, &str)]) -> TempDir {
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

fn selection_of(root: &Path, args: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll output was not valid JSON: {error}\n{stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| {
            file["path"]
                .as_str()
                .expect("path must be a string")
                .to_owned()
        })
        .collect()
}

fn member_files(custom_lib: bool, unit: &str) -> Vec<(&'static str, String)> {
    let (manifest_lib, entry) = if custom_lib {
        ("\n[lib]\npath = \"src/entry.rs\"\n", "appa/src/entry.rs")
    } else {
        ("", "appa/src/lib.rs")
    };
    vec![
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"basec\", \"appa\"]\n".to_owned(),
        ),
        (
            "basec/Cargo.toml",
            "[package]\nname = \"basec\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_owned(),
        ),
        ("basec/src/lib.rs", "pub struct T;\n".to_owned()),
        (
            "appa/Cargo.toml",
            format!(
                "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [dependencies]\nbasec = {{ path = \"../basec\" }}\n{manifest_lib}"
            ),
        ),
        (
            entry,
            "pub mod hub;\npub mod other;\npub mod unit;\npub struct Root;\n".to_owned(),
        ),
        (
            "appa/src/hub/mod.rs",
            "mod left;\nmod right;\npub use self::left::L;\npub use self::right::R;\n".to_owned(),
        ),
        ("appa/src/hub/left.rs", "pub struct L;\n".to_owned()),
        ("appa/src/hub/right.rs", "pub struct R;\n".to_owned()),
        ("appa/src/other.rs", "pub struct O;\n".to_owned()),
        ("appa/src/unit.rs", unit.to_owned()),
    ]
}

fn selections(
    custom_lib: bool,
    unit: &str,
    changed: &str,
) -> Vec<(&'static str, BTreeSet<String>)> {
    let files = member_files(custom_lib, unit);
    let borrowed: Vec<(&str, &str)> = files.iter().map(|(p, c)| (*p, c.as_str())).collect();
    let repo = repo_of(&borrowed);
    vec![
        (
            "default",
            selection_of(repo.path(), &["affected", "--changed", changed]),
        ),
        (
            "test",
            selection_of(
                repo.path(),
                &["affected", "--task", "test", "--changed", changed],
            ),
        ),
    ]
}

fn assert_unit(custom_lib: bool, unit: &str, changed: &str, expected: bool) {
    let failures: Vec<String> = selections(custom_lib, unit, changed)
        .into_iter()
        .filter(|(_, selected)| selected.contains("appa/src/unit.rs") != expected)
        .map(|(task, selected)| format!("task {task}: selected {selected:?}"))
        .collect();
    assert!(
        failures.is_empty(),
        "change of {changed}, expected appa/src/unit.rs selected = {expected}: {failures:#?}"
    );
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_selects_the_unit_for_a_change_of_the_first_item(
) {
    assert_unit(false, UNIT, "appa/src/hub/left.rs", true);
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_selects_the_unit_for_a_change_of_the_second_item(
) {
    assert_unit(false, UNIT, "appa/src/hub/right.rs", true);
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_does_not_select_the_unit_for_a_change_of_a_sibling(
) {
    assert_unit(false, UNIT_WITHOUT_ROOT, "appa/src/other.rs", false);
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_with_a_lib_path_selects_the_unit_for_a_change_of_the_first_item(
) {
    assert_unit(true, UNIT, "appa/src/hub/left.rs", true);
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_with_a_lib_path_selects_the_unit_for_a_change_of_the_second_item(
) {
    assert_unit(true, UNIT, "appa/src/hub/right.rs", true);
}

#[test]
fn crate_path_in_a_nested_use_list_of_an_item_macro_in_a_second_member_with_a_lib_path_does_not_select_the_unit_for_a_change_of_a_sibling(
) {
    assert_unit(true, UNIT_WITHOUT_ROOT, "appa/src/other.rs", false);
}

#[test]
fn crate_root_item_in_a_nested_use_list_of_an_item_macro_in_a_second_member_selects_the_unit_for_a_change_of_the_root(
) {
    assert_unit(false, UNIT, "appa/src/lib.rs", true);
}

#[test]
fn crate_root_item_in_a_nested_use_list_of_an_item_macro_in_a_second_member_with_a_lib_path_selects_the_unit_for_a_change_of_the_root(
) {
    assert_unit(true, UNIT, "appa/src/entry.rs", true);
}
