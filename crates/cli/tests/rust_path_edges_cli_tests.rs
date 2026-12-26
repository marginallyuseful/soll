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
    let mut files: Vec<(&str, &str)> = BASE_FILES
        .iter()
        .copied()
        .filter(|(path, _)| !overrides.iter().any(|(over, _)| over == path))
        .collect();
    files.extend_from_slice(overrides);
    repo_of(&files)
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
    selection_of(root, &["affected", "--changed", changed])
}

fn task_selection(root: &Path, changed: &str) -> BTreeSet<String> {
    selection_of(root, &["affected", "--task", "test", "--changed", changed])
}

fn selection_of(root: &Path, args: &[&str]) -> BTreeSet<String> {
    envelope(root, args)["data"]["files"]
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

const APPA_LIB_WITH_UNIT: &str = "pub mod a;\npub mod helper;\nmod unit;\n";

const APPA_RENAMED_DEPENDENCY: &str =
    "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
     [dependencies]\nbc = { package = \"basec\", path = \"../basec\" }\n";

const APPA_DEV_DEPENDENCY: &str =
    "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
     [dev-dependencies]\nbasec = { path = \"../basec\" }\n";

fn assert_test_target_selected_by_util_change(test_source: &str) {
    assert_change_selects(
        &[("appa/tests/t.rs", test_source)],
        "basec/src/util.rs",
        "appa/tests/t.rs",
    );
}

fn assert_test_target_not_selected_by_util_change(test_source: &str) {
    let repo = workspace(&[("appa/tests/t.rs", test_source)]);
    let selected = selection(repo.path(), "basec/src/util.rs");
    assert!(
        !selected.contains("appa/tests/t.rs"),
        "change of basec/src/util.rs must not select appa/tests/t.rs, selected: {selected:?}"
    );
}

fn assert_unit_selected(unit_source: &str, changed: &str) {
    assert_change_selects(
        &[
            ("appa/src/lib.rs", APPA_LIB_WITH_UNIT),
            ("appa/src/unit.rs", unit_source),
        ],
        changed,
        "appa/src/unit.rs",
    );
}

#[test]
fn rust_path_without_use_in_a_function_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[test]\nfn t() {\n    let x = basec::util::f();\n    assert_eq!(x, 1);\n}\n",
    );
}

#[test]
fn rust_path_in_an_assert_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[test]\nfn t() {\n    assert_eq!(basec::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_vec_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[test]\nfn t() {\n    let v = vec![basec::util::f()];\n    assert_eq!(v.len(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_local_macro_rules_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "macro_rules! call_it {\n    () => {\n        basec::util::f()\n    };\n}\n\n\
         #[test]\nfn t() {\n    assert_eq!(call_it!(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_type_position_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[test]\nfn t() {\n    let _x: Option<basec::util::U> = None;\n}\n",
    );
}

#[test]
fn rust_path_of_a_trait_in_an_impl_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "struct X;\nimpl basec::util::Tr for X {}\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_path_in_a_derive_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[derive(basec::util::Derive)]\nstruct S;\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_path_in_an_attribute_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[basec::util::attr]\nfn marked() {}\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_path_in_a_string_argument_of_an_attribute_does_not_select_the_test_for_a_change_of_the_module(
) {
    assert_test_target_not_selected_by_util_change(
        "struct S {\n    #[serde(with = \"basec::util\")]\n    v: i32,\n}\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_path_in_a_test_case_argument_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[test_case(basec::util::f() => 1)]\nfn t(x: i32) -> i32 {\n    x\n}\n\n#[test]\nfn other() {}\n",
    );
}

#[test]
fn rust_path_in_an_inline_module_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "mod inner {\n    pub fn go() -> i32 {\n        basec::util::f()\n    }\n}\n\n\
         #[test]\nfn t() {\n    assert_eq!(inner::go(), 1);\n}\n",
    );
}

#[test]
fn rust_path_through_a_re_export_of_the_crate_root_selects_the_test_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            (
                "basec/src/lib.rs",
                "pub mod chain;\npub mod util;\npub use chain::f;\n",
            ),
            ("basec/src/chain.rs", "pub use crate::util::f;\n"),
            (
                "appa/tests/t.rs",
                "#[test]\nfn t() {\n    let x = basec::f();\n    assert_eq!(x, 1);\n}\n",
            ),
        ],
        "basec/src/util.rs",
        "appa/tests/t.rs",
    );
}

#[test]
fn rust_path_of_a_renamed_dependency_selects_the_test_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            ("appa/Cargo.toml", APPA_RENAMED_DEPENDENCY),
            (
                "appa/tests/t.rs",
                "#[test]\nfn t() {\n    let x = bc::util::f();\n    assert_eq!(x, 1);\n}\n",
            ),
        ],
        "basec/src/util.rs",
        "appa/tests/t.rs",
    );
}

#[test]
fn rust_path_of_a_dev_dependency_selects_the_test_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            ("appa/Cargo.toml", APPA_DEV_DEPENDENCY),
            (
                "appa/tests/t.rs",
                "#[test]\nfn t() {\n    let x = basec::util::f();\n    assert_eq!(x, 1);\n}\n",
            ),
        ],
        "basec/src/util.rs",
        "appa/tests/t.rs",
    );
}

#[test]
fn rust_path_through_an_aliased_extern_crate_keeps_the_test_selected() {
    assert_test_target_selected_by_util_change(
        "extern crate basec as b;\n\n#[test]\nfn t() {\n    assert_eq!(b::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_through_an_extern_crate_declaration_keeps_the_test_selected() {
    assert_test_target_selected_by_util_change(
        "extern crate basec;\n\n#[test]\nfn t() {\n    assert_eq!(basec::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_crate_path_without_use_selects_the_unit_for_a_change_of_the_module() {
    assert_unit_selected(
        "fn go() -> i32 {\n    crate::a::f()\n}\n\n#[test]\nfn t() {\n    assert_eq!(go(), 3);\n}\n",
        "appa/src/a.rs",
    );
}

#[test]
fn rust_crate_path_in_an_inline_test_module_selects_the_unit_for_a_change_of_the_module() {
    assert_unit_selected(
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        let x = crate::a::f();\n        assert_eq!(x, 3);\n    }\n}\n",
        "appa/src/a.rs",
    );
}

#[test]
fn rust_item_use_in_an_inline_test_module_selects_the_unit_for_a_change_of_the_module() {
    assert_unit_selected(
        "#[cfg(test)]\nmod tests {\n    use crate::helper::h;\n\n    #[test]\n    fn t() {\n        assert_eq!(h(), 2);\n    }\n}\n",
        "appa/src/helper.rs",
    );
}

#[test]
fn rust_item_use_in_a_function_body_selects_the_unit_for_a_change_of_the_module() {
    assert_unit_selected(
        "#[test]\nfn t() {\n    use crate::helper::h;\n    assert_eq!(h(), 2);\n}\n",
        "appa/src/helper.rs",
    );
}

#[test]
fn rust_super_super_path_in_an_inline_test_module_selects_the_unit_for_a_change_of_the_module() {
    assert_unit_selected(
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        let x = super::super::a::f();\n        assert_eq!(x, 3);\n    }\n}\n",
        "appa/src/a.rs",
    );
}

#[test]
fn rust_super_path_of_a_sibling_module_selects_the_test_for_a_change_of_the_sibling() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_p;\n",
            ),
            ("appa/src/unit_p/mod.rs", "mod child;\nmod sib;\n"),
            (
                "appa/src/unit_p/child.rs",
                "#[test]\nfn t() {\n    let x = super::sib::f();\n    assert_eq!(x, 1);\n}\n",
            ),
            ("appa/src/unit_p/sib.rs", "pub fn f() -> i32 {\n    1\n}\n"),
        ],
        "appa/src/unit_p/sib.rs",
        "appa/src/unit_p/child.rs",
    );
}

#[test]
fn rust_super_path_from_a_mod_rs_file_selects_the_test_for_a_change_of_the_parent_child() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_q;\n",
            ),
            (
                "appa/src/unit_q/mod.rs",
                "#[test]\nfn t() {\n    let x = super::a::f();\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "appa/src/a.rs",
        "appa/src/unit_q/mod.rs",
    );
}

#[test]
fn rust_self_path_selects_the_test_for_a_change_of_the_child_module() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_s;\n",
            ),
            (
                "appa/src/unit_s/mod.rs",
                "#[test]\nfn t() {\n    let x = self::sib::f();\n    assert_eq!(x, 1);\n}\n",
            ),
            ("appa/src/unit_s/sib.rs", "pub fn f() -> i32 {\n    1\n}\n"),
        ],
        "appa/src/unit_s/sib.rs",
        "appa/src/unit_s/mod.rs",
    );
}

const PATHS_WITHOUT_AN_EDGE: &str = "use std::collections::HashMap;\n\n#[derive(serde::Serialize, Clone)]\n\
     struct S;\n\nenum Color {\n    Red,\n}\n\n#[test]\nfn t() {\n    let basec = 1;\n    \
     let util = basec + 1;\n    let mut m = HashMap::new();\n    m.insert(util, Color::Red as i32);\n    \
     let v: Vec<u32> = (0..util).collect::<Vec<_>>();\n    let _ = (std::mem::size_of::<u8>(), \
     u32::MAX, f64::from(1u8), Option::Some(v.len()), Self::new());\n    \
     let _ = tokio::spawn(async {});\n    let _ = serde_json::to_string(&1);\n    \
     assert_eq!(core::cmp::max(1, 2), 2);\n    let _ = vec![serde::de::value::Error::custom(\"x\")];\n}\n";

fn affected_edge_count(root: &Path, changed: &str) -> u64 {
    envelope(root, &["affected", "--changed", changed])["data"]["edgeCount"]
        .as_u64()
        .expect("edgeCount must be a number")
}

#[test]
fn rust_path_of_an_external_crate_or_a_local_variable_adds_no_edge() {
    let plain = workspace(&[("appa/tests/t.rs", "#[test]\nfn t() {}\n")]);
    let with_paths = workspace(&[("appa/tests/t.rs", PATHS_WITHOUT_AN_EDGE)]);
    let with_workspace_path = workspace(&[(
        "appa/tests/t.rs",
        "#[test]\nfn t() {\n    let _ = basec::util::f();\n}\n",
    )]);

    let plain_edges = affected_edge_count(plain.path(), "appa/tests/t.rs");
    let path_edges = affected_edge_count(with_paths.path(), "appa/tests/t.rs");
    let workspace_edges = affected_edge_count(with_workspace_path.path(), "appa/tests/t.rs");

    assert_eq!(path_edges, plain_edges, "paths that name no workspace file");
    assert_eq!(
        workspace_edges,
        plain_edges + 1,
        "a path of a workspace crate adds one edge to its entry file"
    );
}

#[test]
fn rust_path_of_an_external_crate_adds_no_edge_in_inspect() {
    let repo = workspace(&[("appa/tests/t.rs", PATHS_WITHOUT_AN_EDGE)]);

    let inspected = envelope(repo.path(), &["inspect", "appa/tests/t.rs"]);

    assert_eq!(
        inspected["data"]["edges"],
        serde_json::json!([]),
        "{inspected}"
    );
}

fn assert_super_glob_child_selected_by_module_and_parent(child_source: &str) {
    let overrides = [
        ("appa/src/lib.rs", "pub mod a;\npub mod helper;\nmod grp;\n"),
        ("appa/src/grp/mod.rs", "mod queue;\n"),
        (
            "appa/src/grp/queue.rs",
            "pub fn f() -> i32 {\n    1\n}\n\n#[cfg(test)]\nmod tests;\n",
        ),
        ("appa/src/grp/queue/tests.rs", child_source),
    ];
    let repo = workspace(&overrides);
    for changed in ["appa/src/grp/queue.rs", "appa/src/grp/mod.rs"] {
        let selected = selection(repo.path(), changed);
        assert!(
            selected.contains("appa/src/grp/queue/tests.rs"),
            "change of {changed} must select appa/src/grp/queue/tests.rs, selected: {selected:?}"
        );
    }
}

#[test]
fn rust_super_glob_in_a_child_file_of_a_file_module_selects_it_for_a_change_of_the_module_and_the_parent(
) {
    assert_super_glob_child_selected_by_module_and_parent(
        "use super::*;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
    );
}

#[test]
fn rust_super_glob_in_a_use_list_of_a_child_file_selects_it_for_a_change_of_the_module_and_the_parent(
) {
    assert_super_glob_child_selected_by_module_and_parent(
        "use super::{f, *};\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
    );
}

#[test]
fn rust_pub_super_glob_in_a_child_file_selects_it_for_a_change_of_the_module_and_the_parent() {
    assert_super_glob_child_selected_by_module_and_parent(
        "pub use super::*;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
    );
}

const ROOT_PACKAGE: &str = "[package]\nname = \"rootp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const ROOT_DEPENDENCY: &str = "\n[dependencies]\nappa = { path = \"appa\" }\n";
const MEMBERS_APPA: &str = "\n[workspace]\nmembers = [\"appa\"]\n";
const MEMBERS_GLOB: &str = "\n[workspace]\nmembers = [\"app*\"]\n";
const MEMBERS_ROOT_AND_APPA: &str = "\n[workspace]\nmembers = [\".\", \"appa\"]\n";

const ROOT_PACKAGE_FILES: [(&str, &str); 9] = [
    ("src/lib.rs", "pub mod helper;\npub mod user;\n"),
    ("src/helper.rs", "pub fn h() {}\n"),
    ("src/user.rs", "pub fn u() {\n    crate::helper::h();\n}\n"),
    ("src/bin/tool.rs", "fn main() {}\n"),
    (
        "tests/bin.rs",
        "#[test]\nfn t() {\n    let _ = env!(\"CARGO_BIN_EXE_tool\");\n}\n",
    ),
    (
        "tests/dep.rs",
        "#[test]\nfn t() {\n    appa::util::f();\n}\n",
    ),
    ("appa/src/lib.rs", "pub mod util;\n"),
    ("appa/src/util.rs", "pub fn f() {}\n"),
    (
        "appa/Cargo.toml",
        "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
];

fn root_package_repo(workspace_table: &str) -> TempDir {
    let manifest = format!("{ROOT_PACKAGE}{ROOT_DEPENDENCY}{workspace_table}");
    let mut files = ROOT_PACKAGE_FILES.to_vec();
    files.push(("Cargo.toml", manifest.as_str()));
    repo_of(&files)
}

fn assert_root_package_change_selects(workspace_table: &str, changed: &str, selected_file: &str) {
    let repo = root_package_repo(workspace_table);
    assert_selects_in_both_tasks(repo.path(), changed, &[selected_file]);
}

fn assert_selects_in_both_tasks(root: &Path, changed: &str, selected_files: &[&str]) {
    for (task, selected) in [
        ("default", selection(root, changed)),
        ("test", task_selection(root, changed)),
    ] {
        for selected_file in selected_files {
            assert!(
                selected.contains(*selected_file),
                "task {task}: change of {changed} must select {selected_file}, selected: {selected:?}"
            );
        }
    }
}

fn assert_root_crate_path(workspace_table: &str) {
    assert_root_package_change_selects(workspace_table, "src/helper.rs", "src/user.rs");
}

fn assert_root_bin_exe(workspace_table: &str) {
    assert_root_package_change_selects(workspace_table, "src/bin/tool.rs", "tests/bin.rs");
}

fn assert_root_dependency_path(workspace_table: &str) {
    assert_root_package_change_selects(workspace_table, "appa/src/util.rs", "tests/dep.rs");
}

#[test]
fn rust_crate_path_in_a_root_package_with_listed_members_selects_the_file_for_a_change_of_the_module(
) {
    assert_root_crate_path(MEMBERS_APPA);
}

#[test]
fn rust_crate_path_in_a_root_package_with_a_member_glob_selects_the_file_for_a_change_of_the_module(
) {
    assert_root_crate_path(MEMBERS_GLOB);
}

#[test]
fn rust_crate_path_in_a_plain_root_package_selects_the_file_for_a_change_of_the_module() {
    assert_root_crate_path("");
}

#[test]
fn rust_crate_path_in_a_root_package_listed_as_a_member_selects_the_file_for_a_change_of_the_module(
) {
    assert_root_crate_path(MEMBERS_ROOT_AND_APPA);
}

#[test]
fn rust_bin_exe_in_a_root_package_with_listed_members_selects_the_test_for_a_change_of_the_binary()
{
    assert_root_bin_exe(MEMBERS_APPA);
}

#[test]
fn rust_bin_exe_in_a_root_package_with_a_member_glob_selects_the_test_for_a_change_of_the_binary() {
    assert_root_bin_exe(MEMBERS_GLOB);
}

#[test]
fn rust_bin_exe_in_a_plain_root_package_selects_the_test_for_a_change_of_the_binary() {
    assert_root_bin_exe("");
}

#[test]
fn rust_bin_exe_in_a_root_package_listed_as_a_member_selects_the_test_for_a_change_of_the_binary() {
    assert_root_bin_exe(MEMBERS_ROOT_AND_APPA);
}

#[test]
fn rust_dependency_path_in_a_root_package_with_listed_members_selects_the_test_for_a_change_of_the_dependency(
) {
    assert_root_dependency_path(MEMBERS_APPA);
}

#[test]
fn rust_dependency_path_in_a_root_package_with_a_member_glob_selects_the_test_for_a_change_of_the_dependency(
) {
    assert_root_dependency_path(MEMBERS_GLOB);
}

#[test]
fn rust_dependency_path_in_a_plain_root_package_selects_the_test_for_a_change_of_the_dependency() {
    assert_root_dependency_path("");
}

#[test]
fn rust_dependency_path_in_a_root_package_listed_as_a_member_selects_the_test_for_a_change_of_the_dependency(
) {
    assert_root_dependency_path(MEMBERS_ROOT_AND_APPA);
}

const USER_WITH_USE_AND_PATH: &str =
    "use crate::helper::h;\n\npub fn u() {\n    h();\n    crate::helper::h();\n}\n";

fn assert_import_edge_of_the_use_stays(workspace_table: &str) {
    let manifest = format!("{ROOT_PACKAGE}{ROOT_DEPENDENCY}{workspace_table}");
    let mut files = ROOT_PACKAGE_FILES.to_vec();
    files.retain(|(path, _)| *path != "src/user.rs");
    files.push(("src/user.rs", USER_WITH_USE_AND_PATH));
    files.push(("Cargo.toml", manifest.as_str()));
    let repo = repo_of(&files);
    let inspected = envelope(repo.path(), &["inspect", "src/user.rs"]);
    let edges: Vec<&serde_json::Value> = inspected["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == "src/user.rs" && edge["to"] == "src/helper.rs")
        .collect();
    assert_eq!(edges.len(), 1, "{edges:?}");
    assert_eq!(edges[0]["rawSpecifier"], "helper::h", "{edges:?}");
    assert_eq!(edges[0]["kind"], "Resolved", "{edges:?}");
}

#[test]
fn rust_use_that_the_import_reducer_resolves_keeps_its_edge_in_a_root_package_with_listed_members()
{
    assert_import_edge_of_the_use_stays(MEMBERS_APPA);
}

#[test]
fn rust_use_that_the_import_reducer_resolves_keeps_its_edge_in_a_root_package_with_a_member_glob() {
    assert_import_edge_of_the_use_stays(MEMBERS_GLOB);
}

#[test]
fn rust_crate_path_in_a_root_package_with_a_workspace_table_selects_the_file_for_a_change_of_the_module(
) {
    assert_change_selects(
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"rootp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
            ),
            ("src/lib.rs", "pub mod a;\nmod unit_r;\n"),
            ("src/a.rs", "pub fn f() -> i32 {\n    3\n}\n"),
            (
                "src/unit_r.rs",
                "#[test]\nfn t() {\n    let x = crate::a::f();\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "src/a.rs",
        "src/unit_r.rs",
    );
}

const OWN_NAME_FILES: [(&str, &str); 7] = [
    ("src/lib.rs", "pub mod helper;\n"),
    ("src/helper.rs", "pub fn h() {}\n"),
    ("src/main.rs", "fn main() {\n    rootp::helper::h();\n}\n"),
    (
        "tests/own.rs",
        "#[test]\nfn t() {\n    rootp::helper::h();\n}\n",
    ),
    (
        "tests/cli.rs",
        "#[test]\nfn t() {\n    let _ = env!(\"CARGO_BIN_EXE_rootp\");\n}\n",
    ),
    ("appa/src/lib.rs", "pub fn a() {}\n"),
    (
        "appa/Cargo.toml",
        "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
];

fn assert_own_crate_name_path(workspace_table: &str) {
    let manifest = format!("{ROOT_PACKAGE}{workspace_table}");
    let mut files = OWN_NAME_FILES.to_vec();
    files.push(("Cargo.toml", manifest.as_str()));
    let repo = repo_of(&files);
    assert_selects_in_both_tasks(
        repo.path(),
        "src/helper.rs",
        &["src/main.rs", "tests/cli.rs", "tests/own.rs"],
    );
}

#[test]
fn rust_own_crate_name_in_a_root_package_with_listed_members_selects_the_files_for_a_change_of_the_module(
) {
    assert_own_crate_name_path(MEMBERS_APPA);
}

#[test]
fn rust_own_crate_name_in_a_root_package_with_a_member_glob_selects_the_files_for_a_change_of_the_module(
) {
    assert_own_crate_name_path(MEMBERS_GLOB);
}

#[test]
fn rust_own_crate_name_in_a_root_package_with_an_empty_workspace_table_selects_the_files_for_a_change_of_the_module(
) {
    assert_own_crate_name_path("\n[workspace]\n");
}

#[test]
fn rust_own_crate_name_in_a_plain_root_package_selects_the_files_for_a_change_of_the_module() {
    assert_own_crate_name_path("");
}

#[test]
fn rust_own_crate_name_in_a_root_package_listed_as_a_member_selects_the_files_for_a_change_of_the_module(
) {
    assert_own_crate_name_path(MEMBERS_ROOT_AND_APPA);
}

fn excluded_package_repo(workspace_table: &str) -> TempDir {
    let manifest = format!("{ROOT_PACKAGE}{workspace_table}");
    repo_of(&[
        ("Cargo.toml", manifest.as_str()),
        ("src/lib.rs", "pub mod util;\n"),
        ("src/util.rs", "pub fn f() {}\n"),
        ("appa/src/lib.rs", "pub fn a() {}\n"),
        (
            "appa/Cargo.toml",
            "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "fuzz/Cargo.toml",
            "[package]\nname = \"fz\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("fuzz/src/lib.rs", "pub mod util;\npub mod user;\n"),
        ("fuzz/src/util.rs", "pub fn f() {}\n"),
        (
            "fuzz/src/user.rs",
            "pub fn u() {\n    crate::util::f();\n}\n",
        ),
    ])
}

fn edge_targets(root: &Path, file: &str) -> Vec<String> {
    let inspected = envelope(root, &["inspect", file]);
    inspected["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| {
            edge["to"]
                .as_str()
                .expect("to must be a string")
                .to_string()
        })
        .collect()
}

#[test]
fn rust_crate_path_in_an_excluded_package_gets_no_edge_to_a_file_of_the_root_package() {
    let repo = excluded_package_repo("\n[workspace]\nmembers = [\"appa\"]\nexclude = [\"fuzz\"]\n");
    let targets = edge_targets(repo.path(), "fuzz/src/user.rs");
    assert!(
        !targets.contains(&"src/util.rs".to_string()),
        "fuzz/src/user.rs belongs to the nearest manifest: {targets:?}"
    );
}

#[test]
fn rust_crate_path_in_a_root_package_with_an_excluded_package_selects_the_root_file() {
    let repo = excluded_package_repo("\n[workspace]\nmembers = [\"appa\"]\nexclude = [\"fuzz\"]\n");
    assert_selects_in_both_tasks(repo.path(), "src/util.rs", &["src/lib.rs"]);
}

fn path_dependency_repo() -> TempDir {
    let manifest = |name: &str, dependencies: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{dependencies}"
        )
    };
    let appa = manifest("appa", "\n[dependencies]\nappb = { path = \"../appb\" }\n");
    let appb = manifest("appb", "");
    repo_of(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"appa\"]\n"),
        ("appa/Cargo.toml", appa.as_str()),
        ("appa/src/lib.rs", "pub fn a() {}\n"),
        ("appb/Cargo.toml", appb.as_str()),
        ("appb/src/lib.rs", "pub mod util;\npub mod user;\n"),
        ("appb/src/util.rs", "pub fn f() {}\n"),
        (
            "appb/src/user.rs",
            "pub fn u() {\n    crate::util::f();\n}\n",
        ),
        (
            "appb/tests/t.rs",
            "#[test]\nfn t() {\n    appb::user::u();\n}\n",
        ),
    ])
}

#[test]
fn rust_crate_path_in_a_path_dependency_that_no_members_list_names_selects_the_file_for_a_change_of_the_module(
) {
    let repo = path_dependency_repo();
    assert_selects_in_both_tasks(
        repo.path(),
        "appb/src/util.rs",
        &["appb/src/user.rs", "appb/tests/t.rs"],
    );
}

const WORKSPACE_WITH_RENAMED_DEPENDENCY: &str =
    "[workspace]\nresolver = \"2\"\nmembers = [\"basec\", \"appa\"]\n\n\
     [workspace.dependencies]\nbc = { package = \"basec\", path = \"basec\" }\n";

const APPA_INHERITED_RENAMED_DEPENDENCY: &str =
    "[package]\nname = \"appa\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
     [dependencies]\nbc = { workspace = true }\n";

#[test]
fn rust_path_of_a_renamed_workspace_dependency_selects_the_test_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            ("Cargo.toml", WORKSPACE_WITH_RENAMED_DEPENDENCY),
            ("appa/Cargo.toml", APPA_INHERITED_RENAMED_DEPENDENCY),
            (
                "appa/tests/t.rs",
                "#[test]\nfn t() {\n    let x = bc::util::f();\n    assert_eq!(x, 1);\n}\n",
            ),
        ],
        "basec/src/util.rs",
        "appa/tests/t.rs",
    );
}

#[test]
fn rust_path_of_a_direct_renamed_dependency_keeps_its_edge_when_a_member_inherits_the_same_name() {
    const USE_BC: &str =
        "#[test]\nfn t() {\n    let x = bc::util::f();\n    assert_eq!(x, 1);\n}\n";
    let package = |name: &str, dependency: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
             [dependencies]\n{dependency}\n"
        )
    };
    let appa = package("appa", "bc = { package = \"basec\", path = \"../basec\" }");
    let appb = package("appb", "bc = { workspace = true }");
    let repo = workspace(&[
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"basec\", \"otherc\", \"appa\", \"appb\"]\n\n\
             [workspace.dependencies]\nbc = { package = \"otherc\", path = \"otherc\" }\n",
        ),
        (
            "otherc/Cargo.toml",
            "[package]\nname = \"otherc\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("otherc/src/lib.rs", "pub mod util;\n"),
        ("otherc/src/util.rs", "pub fn f() -> i32 {\n    1\n}\n"),
        ("appa/Cargo.toml", &appa),
        ("appa/tests/t.rs", USE_BC),
        ("appb/Cargo.toml", &appb),
        ("appb/src/lib.rs", ""),
        ("appb/tests/t.rs", USE_BC),
    ]);

    let direct = selection(repo.path(), "basec/src/util.rs");

    assert!(direct.contains("appa/tests/t.rs"), "selected: {direct:?}");
    assert!(!direct.contains("appb/tests/t.rs"), "selected: {direct:?}");
}

const SAME_SPECIFIER_FILES: [(&str, &str); 5] = [
    ("appa/src/lib.rs", "pub mod a;\npub mod helper;\npub mod sub;\n"),
    ("appa/src/sub.rs", "pub mod helper;\nmod inner;\n"),
    ("appa/src/sub/helper.rs", "pub fn h() -> i32 {\n    4\n}\n"),
    (
        "appa/src/sub/inner.rs",
        "use crate::helper::h;\nuse super::helper::h as g;\n\n#[test]\nfn t() {\n    assert_eq!(h() + g(), 6);\n}\n",
    ),
    ("appa/tests/.keep", ""),
];

#[test]
fn rust_crate_use_and_super_use_of_one_path_select_the_file_for_a_change_of_the_crate_module() {
    assert_change_selects(
        &SAME_SPECIFIER_FILES,
        "appa/src/helper.rs",
        "appa/src/sub/inner.rs",
    );
}

#[test]
fn rust_crate_use_and_super_use_of_one_path_keep_the_edge_of_main_to_the_super_module() {
    assert_change_selects(
        &SAME_SPECIFIER_FILES,
        "appa/src/sub/helper.rs",
        "appa/src/sub/inner.rs",
    );
}

#[test]
fn rust_use_with_a_leading_path_separator_at_the_top_level_selects_the_test_for_a_change_of_the_crate(
) {
    assert_change_selects(
        &[(
            "appa/tests/lead.rs",
            "use ::basec::{T};\n\n#[test]\nfn t() {\n    let _ = T;\n}\n",
        )],
        "basec/src/lib.rs",
        "appa/tests/lead.rs",
    );
}

#[test]
fn rust_use_without_a_leading_path_separator_keeps_the_edge_of_main_to_the_crate() {
    assert_change_selects(
        &[(
            "appa/tests/plain_use.rs",
            "use basec::{T};\n\n#[test]\nfn t() {\n    let _ = T;\n}\n",
        )],
        "basec/src/lib.rs",
        "appa/tests/plain_use.rs",
    );
}
