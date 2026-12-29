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
fn rust_path_in_an_assert_macro_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[test]\nfn t() {\n    assert_eq!(basec::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_vec_macro_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[test]\nfn t() {\n    let v = vec![basec::util::f()];\n    assert_eq!(v.len(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_local_macro_rules_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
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
fn rust_path_in_a_derive_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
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
fn rust_path_in_a_test_case_argument_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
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

#[test]
fn rust_path_to_an_item_of_the_crate_root_selects_the_file_for_a_change_of_the_crate_root() {
    assert_change_selects(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit_r;\n\npub const ROOT: i32 = 3;\n",
            ),
            (
                "appa/src/unit_r.rs",
                "#[test]\nfn t() {\n    let x = crate::ROOT;\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "appa/src/lib.rs",
        "appa/src/unit_r.rs",
    );
}

#[test]
fn rust_super_use_in_a_function_of_a_submodule_file_selects_it_for_a_change_of_the_parent_module() {
    assert_change_selects(
        &[
            ("appa/src/a.rs", "pub mod sub;\n\npub fn f() -> i32 {\n    3\n}\n"),
            (
                "appa/src/a/sub.rs",
                "#[test]\nfn t() {\n    use super::f;\n    let x = f();\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "appa/src/a.rs",
        "appa/src/a/sub.rs",
    );
}

#[test]
fn rust_path_to_an_item_of_the_bin_crate_root_selects_the_file_for_a_change_of_main_rs() {
    assert_change_selects(
        &[
            (
                "appa/src/main.rs",
                "mod unit_m;\n\nconst ROOT: i32 = 3;\n\nfn main() {\n    println!(\"{ROOT}\");\n}\n",
            ),
            (
                "appa/src/unit_m.rs",
                "#[test]\nfn t() {\n    let x = crate::ROOT;\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "appa/src/main.rs",
        "appa/src/unit_m.rs",
    );
}

#[test]
fn rust_top_level_super_use_in_a_submodule_file_selects_it_for_a_change_of_the_parent_module() {
    assert_change_selects(
        &[
            (
                "appa/src/a.rs",
                "pub mod sub;\n\npub fn f() -> i32 {\n    3\n}\n",
            ),
            (
                "appa/src/a/sub.rs",
                "use super::f;\n\n#[test]\nfn t() {\n    let x = f();\n    assert_eq!(x, 3);\n}\n",
            ),
        ],
        "appa/src/a.rs",
        "appa/src/a/sub.rs",
    );
}

#[test]
fn rust_top_level_super_use_that_names_a_module_file_keeps_its_edge_and_adds_no_parent_edge() {
    let repo = workspace(&[
        (
            "appa/src/a.rs",
            "pub mod sub;\npub mod sib;\n\npub fn f() -> i32 {\n    3\n}\n",
        ),
        ("appa/src/a/sib.rs", "pub fn f() -> i32 {\n    1\n}\n"),
        (
            "appa/src/a/sub.rs",
            "use super::sib::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
        ),
    ]);

    let by_module = selection(repo.path(), "appa/src/a/sib.rs");
    let by_parent = selection(repo.path(), "appa/src/a.rs");

    assert!(by_module.contains("appa/src/a/sub.rs"), "{by_module:?}");
    assert!(!by_parent.contains("appa/src/a/sub.rs"), "{by_parent:?}");
}

#[test]
fn rust_crate_path_that_names_a_module_file_keeps_its_edge_and_adds_no_crate_root_edge() {
    let repo = workspace(&[
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod unit_r;\n",
        ),
        (
            "appa/src/unit_r.rs",
            "#[test]\nfn t() {\n    let x = crate::helper::h();\n    assert_eq!(x, 2);\n}\n",
        ),
    ]);

    let by_module = selection(repo.path(), "appa/src/helper.rs");
    let by_root = selection(repo.path(), "appa/src/lib.rs");

    assert!(by_module.contains("appa/src/unit_r.rs"), "{by_module:?}");
    assert!(!by_root.contains("appa/src/unit_r.rs"), "{by_root:?}");
}

const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

type Layout = (
    &'static str,
    &'static str,
    Vec<(&'static str, &'static str)>,
);

fn package_layouts() -> Vec<Layout> {
    vec![
        (
            "single root package",
            "",
            vec![("Cargo.toml", PACKAGE_MANIFEST)],
        ),
        (
            "nested package outside the workspace",
            "pkg/",
            vec![
                (
                    "Cargo.toml",
                    "[workspace]\nmembers = [\"other\"]\nresolver = \"2\"\n",
                ),
                (
                    "other/Cargo.toml",
                    "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
                ),
                ("other/src/lib.rs", ""),
                ("pkg/Cargo.toml", PACKAGE_MANIFEST),
            ],
        ),
        (
            "root package that is also the workspace root",
            "",
            vec![
                (
                    "Cargo.toml",
                    "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                     [workspace]\nmembers = [\"member\"]\n",
                ),
                (
                    "member/Cargo.toml",
                    "[package]\nname = \"member\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
                ),
                ("member/src/lib.rs", ""),
            ],
        ),
        (
            "listed workspace member",
            "pkg/",
            vec![
                (
                    "Cargo.toml",
                    "[workspace]\nmembers = [\"pkg\"]\nresolver = \"2\"\n",
                ),
                ("pkg/Cargo.toml", PACKAGE_MANIFEST),
            ],
        ),
    ]
}

fn assert_change_selects_in_each_layout(
    sources: &[(&str, &str)],
    changed: &str,
    selected_file: &str,
) {
    let mut failures: Vec<String> = Vec::new();
    for (layout, prefix, manifests) in package_layouts() {
        let paths: Vec<(String, &str)> = sources
            .iter()
            .map(|(path, content)| (format!("{prefix}src/{path}"), *content))
            .collect();
        let mut files: Vec<(&str, &str)> = manifests;
        files.extend(
            paths
                .iter()
                .map(|(path, content)| (path.as_str(), *content)),
        );
        let repo = repo_of(&files);
        let selected = selection(repo.path(), &format!("{prefix}src/{changed}"));
        if !selected.contains(&format!("{prefix}src/{selected_file}")) {
            failures.push(format!("{layout}: selected {selected:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "change of {changed} must select {selected_file}: {failures:#?}"
    );
}

#[test]
fn rust_top_level_super_use_of_a_crate_root_item_selects_it_for_a_change_of_the_root_in_each_layout(
) {
    assert_change_selects_in_each_layout(
        &[
            ("lib.rs", "pub mod user;\n\npub fn f() -> i32 {\n    3\n}\n"),
            (
                "user.rs",
                "use super::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n",
            ),
        ],
        "lib.rs",
        "user.rs",
    );
}

#[test]
fn rust_top_level_super_use_in_a_child_of_a_file_module_selects_it_for_a_change_of_the_parent_in_each_layout(
) {
    assert_change_selects_in_each_layout(
        &[
            ("lib.rs", "pub mod a;\n"),
            ("a.rs", "pub mod sub;\n\npub fn f() -> i32 {\n    3\n}\n"),
            (
                "a/sub.rs",
                "use super::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n",
            ),
        ],
        "a.rs",
        "a/sub.rs",
    );
}

#[test]
fn rust_top_level_super_glob_in_a_child_of_a_file_module_keeps_its_edge_in_each_layout() {
    assert_change_selects_in_each_layout(
        &[
            ("lib.rs", "pub mod a;\n"),
            ("a.rs", "pub mod sub;\n\npub fn f() -> i32 {\n    3\n}\n"),
            (
                "a/sub.rs",
                "use super::*;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n",
            ),
        ],
        "a.rs",
        "a/sub.rs",
    );
}

#[test]
fn rust_top_level_super_use_that_names_a_module_file_keeps_its_edge_in_each_layout() {
    for (layout, prefix, manifests) in package_layouts() {
        let sources = [
            ("lib.rs", "pub mod a;\n"),
            (
                "a.rs",
                "pub mod sub;\npub mod sib;\n\npub fn f() -> i32 {\n    3\n}\n",
            ),
            ("a/sib.rs", "pub fn f() -> i32 {\n    1\n}\n"),
            (
                "a/sub.rs",
                "use super::sib::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
            ),
        ];
        let paths: Vec<(String, &str)> = sources
            .iter()
            .map(|(path, content)| (format!("{prefix}src/{path}"), *content))
            .collect();
        let mut files: Vec<(&str, &str)> = manifests;
        files.extend(
            paths
                .iter()
                .map(|(path, content)| (path.as_str(), *content)),
        );
        let repo = repo_of(&files);

        let by_module = selection(repo.path(), &format!("{prefix}src/a/sib.rs"));
        let by_parent = selection(repo.path(), &format!("{prefix}src/a.rs"));

        assert!(
            by_module.contains(&format!("{prefix}src/a/sub.rs")),
            "{layout}: {by_module:?}"
        );
        assert!(
            !by_parent.contains(&format!("{prefix}src/a/sub.rs")),
            "{layout}: {by_parent:?}"
        );
    }
}

const CRATE_ITEM_TEST: &str =
    "#[test]\nfn t() {\n    let x = crate::ROOT;\n    assert_eq!(x, 3);\n}\n";

fn crate_root_item_selection(sources: &[(&str, &str)], changed: &str) -> BTreeSet<String> {
    let repo = workspace(sources);
    selection(repo.path(), changed)
}

#[test]
fn rust_crate_path_in_a_lib_module_adds_no_edge_to_main_rs_when_only_the_lib_declares_it() {
    let sources = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod unit_l;\n\npub const ROOT: i32 = 3;\n",
        ),
        ("appa/src/main.rs", "fn main() {}\n"),
        ("appa/src/unit_l.rs", CRATE_ITEM_TEST),
    ];

    let by_main = crate_root_item_selection(&sources, "appa/src/main.rs");
    let by_lib = crate_root_item_selection(&sources, "appa/src/lib.rs");

    assert!(!by_main.contains("appa/src/unit_l.rs"), "{by_main:?}");
    assert!(by_lib.contains("appa/src/unit_l.rs"), "{by_lib:?}");
}

#[test]
fn rust_crate_path_in_a_main_module_adds_no_edge_to_lib_rs_when_only_main_declares_it() {
    let sources = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\n\npub const ROOT: i32 = 3;\n",
        ),
        (
            "appa/src/main.rs",
            "mod unit_m;\n\nconst ROOT: i32 = 3;\n\nfn main() {}\n",
        ),
        ("appa/src/unit_m.rs", CRATE_ITEM_TEST),
    ];

    let by_main = crate_root_item_selection(&sources, "appa/src/main.rs");
    let by_lib = crate_root_item_selection(&sources, "appa/src/lib.rs");

    assert!(by_main.contains("appa/src/unit_m.rs"), "{by_main:?}");
    assert!(!by_lib.contains("appa/src/unit_m.rs"), "{by_lib:?}");
}

#[test]
fn rust_crate_path_in_a_module_of_both_roots_keeps_both_edges() {
    let sources = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod unit_s;\n\npub const ROOT: i32 = 3;\n",
        ),
        (
            "appa/src/main.rs",
            "mod unit_s;\n\nconst ROOT: i32 = 3;\n\nfn main() {}\n",
        ),
        ("appa/src/unit_s.rs", CRATE_ITEM_TEST),
    ];

    let by_main = crate_root_item_selection(&sources, "appa/src/main.rs");
    let by_lib = crate_root_item_selection(&sources, "appa/src/lib.rs");

    assert!(by_main.contains("appa/src/unit_s.rs"), "{by_main:?}");
    assert!(by_lib.contains("appa/src/unit_s.rs"), "{by_lib:?}");
}

#[test]
fn rust_crate_path_in_a_module_that_no_root_declares_keeps_both_edges() {
    let sources = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\n\npub const ROOT: i32 = 3;\n",
        ),
        ("appa/src/main.rs", "const ROOT: i32 = 3;\n\nfn main() {}\n"),
        ("appa/src/orphan.rs", CRATE_ITEM_TEST),
    ];

    let by_main = crate_root_item_selection(&sources, "appa/src/main.rs");
    let by_lib = crate_root_item_selection(&sources, "appa/src/lib.rs");

    assert!(by_main.contains("appa/src/orphan.rs"), "{by_main:?}");
    assert!(by_lib.contains("appa/src/orphan.rs"), "{by_lib:?}");
}

#[test]
fn rust_crate_path_in_a_nested_lib_module_adds_no_edge_to_main_rs() {
    let sources = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod outer;\n\npub const ROOT: i32 = 3;\n",
        ),
        ("appa/src/main.rs", "fn main() {}\n"),
        ("appa/src/outer.rs", "mod inner;\n"),
        ("appa/src/outer/inner.rs", CRATE_ITEM_TEST),
    ];

    let by_main = crate_root_item_selection(&sources, "appa/src/main.rs");
    let by_lib = crate_root_item_selection(&sources, "appa/src/lib.rs");

    assert!(!by_main.contains("appa/src/outer/inner.rs"), "{by_main:?}");
    assert!(by_lib.contains("appa/src/outer/inner.rs"), "{by_lib:?}");
}

const HIDDEN_X_FORMS: [(&str, &str); 6] = [
    (
        "macro_rules with mod inside",
        "macro_rules! m {\n    () => {\n        mod x;\n    };\n}\nm!();\n",
    ),
    (
        "item macro that passes items through",
        "macro_rules! d {\n    ($($i:item)*) => {\n        $($i)*\n    };\n}\nd! {\n    mod x;\n}\n",
    ),
    (
        "cfg_if",
        "cfg_if! {\n    if #[cfg(unix)] {\n        mod x;\n    }\n}\n",
    ),
    ("include of a module list", "include!(\"mods.in.rs\");\n"),
    (
        "path module inside an inline module",
        "#[cfg(unix)]\nmod w {\n    #[path = \"../x.rs\"]\n    mod x;\n}\n",
    ),
    ("module shadowed by a use", "mod x;\nuse crate::x as _y;\n"),
];

const READABLE_X_ROOT: &str = "mod x;\n";

fn selection_for_task(root: &Path, changed: &str, task: Option<&str>) -> BTreeSet<String> {
    let mut args = vec!["affected", "--changed", changed];
    args.extend(task.map(|task| ["--task", task]).into_iter().flatten());
    envelope(root, &args)["data"]["files"]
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

fn hidden_form_failures(hidden_in_lib: bool, forms: &[(&str, &str)]) -> Vec<String> {
    let mut failures = Vec::new();
    for (name, form) in forms {
        let (lib_head, main_head) = if hidden_in_lib {
            (*form, READABLE_X_ROOT)
        } else {
            (READABLE_X_ROOT, *form)
        };
        let lib = format!("{lib_head}\npub const ROOT: i32 = 3;\n");
        let main = format!("{main_head}\nconst ROOT: i32 = 3;\n\nfn main() {{}}\n");
        let sources = [
            ("appa/src/lib.rs", lib.as_str()),
            ("appa/src/main.rs", main.as_str()),
            ("appa/src/x.rs", CRATE_ITEM_TEST),
            ("appa/src/mods.in.rs", "mod x;\n"),
        ];
        let changed = if hidden_in_lib {
            "appa/src/lib.rs"
        } else {
            "appa/src/main.rs"
        };
        let repo = workspace(&sources);
        for task in [Some("test"), None] {
            let selected = selection_for_task(repo.path(), changed, task);
            if !selected.contains("appa/src/x.rs") {
                failures.push(format!("{name}, task {task:?}: {selected:?}"));
            }
        }
    }
    failures
}

#[test]
fn rust_crate_path_keeps_the_lib_edge_when_the_lib_declares_the_module_in_a_hidden_form() {
    let failures = hidden_form_failures(true, &HIDDEN_X_FORMS);
    assert!(
        failures.is_empty(),
        "a change of lib.rs must select x.rs:\n{}",
        failures.join("\n")
    );
}

#[test]
fn rust_crate_path_keeps_the_main_edge_when_main_declares_the_module_in_a_hidden_form() {
    let failures = hidden_form_failures(false, &HIDDEN_X_FORMS);
    assert!(
        failures.is_empty(),
        "a change of main.rs must select x.rs:\n{}",
        failures.join("\n")
    );
}

#[test]
fn rust_crate_path_drops_the_other_root_edge_when_the_tree_has_only_readable_items() {
    let readable = "mod x;\nuse crate::x::g;\nuse crate::error;\n\nfn run() {\n    println!(\"{}\", vec![1].len());\n}\n";
    for task in [Some("test"), None] {
        let lib = format!("{readable}\npub const ROOT: i32 = 3;\n");
        let sources = [
            ("appa/src/lib.rs", lib.as_str()),
            ("appa/src/main.rs", "fn main() {}\n"),
            ("appa/src/x.rs", CRATE_ITEM_TEST),
            ("appa/src/error.rs", "pub fn e() {}\n"),
        ];
        let repo = workspace(&sources);
        let by_main = selection_for_task(repo.path(), "appa/src/main.rs", task);
        let by_lib = selection_for_task(repo.path(), "appa/src/lib.rs", task);
        assert!(!by_main.contains("appa/src/x.rs"), "{task:?}: {by_main:?}");
        assert!(by_lib.contains("appa/src/x.rs"), "{task:?}: {by_lib:?}");
    }
}

fn assert_both_tasks_select(sources: &[(&str, &str)], changed: &str, selected: &str) {
    let repo = workspace(sources);
    let failures: Vec<String> = [Some("test"), None]
        .into_iter()
        .filter_map(|task| {
            let got = selection_for_task(repo.path(), changed, task);
            (!got.contains(selected)).then(|| format!("{task:?}: {got:?}"))
        })
        .collect();
    assert!(failures.is_empty(), "{changed}: {}", failures.join("; "));
}

#[test]
fn rust_crate_path_keeps_both_root_edges_when_no_tree_has_the_file_and_one_tree_is_unreadable() {
    let lib = "const _: () = {\n    #[path = \"x.rs\"]\n    mod x;\n};\npub const R: u8 = 0;\n";
    let main = "thread_local! {\n    static A: u8 = 0;\n}\nconst R: u8 = 0;\nfn main() {}\n";
    let sources = [
        ("appa/src/lib.rs", lib),
        ("appa/src/main.rs", main),
        ("appa/src/x.rs", CRATE_ITEM_TEST),
    ];
    assert_both_tasks_select(&sources, "appa/src/lib.rs", "appa/src/x.rs");
    assert_both_tasks_select(&sources, "appa/src/main.rs", "appa/src/x.rs");
}

#[test]
fn rust_crate_path_keeps_the_lib_edge_when_the_lib_declares_the_module_in_a_block() {
    let lib = "const _: () = {\n    mod x;\n};\npub const R: u8 = 0;\n";
    let sources = [
        ("appa/src/lib.rs", lib),
        (
            "appa/src/main.rs",
            "mod x;\nconst R: u8 = 0;\nfn main() {}\n",
        ),
        ("appa/src/x.rs", CRATE_ITEM_TEST),
    ];
    assert_both_tasks_select(&sources, "appa/src/lib.rs", "appa/src/x.rs");
}

#[test]
fn rust_crate_path_keeps_the_lib_edge_when_the_lib_declares_the_module_in_a_function_body() {
    let lib = "fn f() {\n    mod x;\n}\npub const R: u8 = 0;\n";
    let sources = [
        ("appa/src/lib.rs", lib),
        (
            "appa/src/main.rs",
            "mod x;\nconst R: u8 = 0;\nfn main() {}\n",
        ),
        ("appa/src/x.rs", CRATE_ITEM_TEST),
    ];
    assert_both_tasks_select(&sources, "appa/src/lib.rs", "appa/src/x.rs");
}

#[test]
fn rust_inline_module_with_a_raw_path_string_keeps_the_edge_to_its_nested_module() {
    let sources = [
        (
            "appa/src/lib.rs",
            "#[path = r\"w\"]\nmod w {\n    pub mod z;\n}\n\n#[cfg(test)]\nmod t {\n    #[test]\n    fn t() {\n        assert_eq!(crate::w::z::Z, 1);\n    }\n}\n",
        ),
        ("appa/src/w/z.rs", "pub const Z: u8 = 1;\n"),
    ];
    assert_both_tasks_select(&sources, "appa/src/w/z.rs", "appa/src/w/z.rs");
    assert_both_tasks_select(&sources, "appa/src/w/z.rs", "appa/src/lib.rs");
}

#[test]
fn rust_module_with_a_raw_path_string_keeps_the_edge_from_its_declarer() {
    let sources = [
        ("appa/src/lib.rs", "#[path = r\"x.rs\"]\npub mod y;\n"),
        ("appa/src/x.rs", "pub const Z: u8 = 1;\n"),
    ];
    assert_both_tasks_select(&sources, "appa/src/x.rs", "appa/src/lib.rs");
}

#[test]
fn rust_crate_path_keeps_the_lib_edge_when_a_cfg_attr_path_is_a_raw_string() {
    for path in ["r\"x.rs\"", "r#\"x.rs\"#", "r##\"x.rs\"##"] {
        for attr in ["cfg_attr(unix, path = ", "path = "] {
            let close = if attr.starts_with("cfg_attr") {
                ")"
            } else {
                ""
            };
            let lib = format!("#[{attr}{path}{close}]\nmod imp;\npub const R: u8 = 0;\n");
            let sources = [
                ("appa/src/lib.rs", lib.as_str()),
                (
                    "appa/src/main.rs",
                    "mod x;\nconst R: u8 = 0;\nfn main() {}\n",
                ),
                ("appa/src/x.rs", CRATE_ITEM_TEST),
                ("appa/src/imp.rs", "pub fn f() {}\n"),
            ];
            assert_both_tasks_select(&sources, "appa/src/lib.rs", "appa/src/x.rs");
        }
    }
}

#[test]
fn rust_crate_path_keeps_the_lib_edge_when_an_attribute_macro_may_declare_the_module() {
    for attribute in [
        "#[declare_x]",
        "#[declare_x(\"x\")]",
        "#[some::declare_x]",
        "#[cfg_attr(unix, declare_x)]",
        "#[cfg_attr(unix, cfg_attr(unix, declare_x))]",
        "#[derive(Debug)]\n#[declare_x]",
    ] {
        let lib = format!("{attribute}\nstruct S;\npub const R: u8 = 0;\n");
        let sources = [
            ("appa/src/lib.rs", lib.as_str()),
            (
                "appa/src/main.rs",
                "mod x;\nconst R: u8 = 0;\nfn main() {}\n",
            ),
            ("appa/src/x.rs", CRATE_ITEM_TEST),
        ];
        assert_both_tasks_select(&sources, "appa/src/lib.rs", "appa/src/x.rs");
    }
}

#[test]
fn rust_crate_path_drops_the_other_root_edge_when_the_tree_has_only_builtin_attributes() {
    let lib = "#[derive(Debug, Clone)]\n#[allow(dead_code)]\nstruct S;\n\n#[cfg(test)]\n#[cfg_attr(unix, allow(unused))]\nmod t {\n    #[test]\n    #[ignore]\n    fn f() {}\n}\n\n#[inline]\n#[must_use]\n#[cfg_attr(unix, doc = \"a, b\")]\nfn g() {}\n\npub const R: u8 = 0;\n";
    let sources = [
        ("appa/src/lib.rs", lib),
        (
            "appa/src/main.rs",
            "mod x;\nconst R: u8 = 0;\nfn main() {}\n",
        ),
        ("appa/src/x.rs", CRATE_ITEM_TEST),
    ];
    let repo = workspace(&sources);
    for task in [Some("test"), None] {
        let by_lib = selection_for_task(repo.path(), "appa/src/lib.rs", task);
        assert!(!by_lib.contains("appa/src/x.rs"), "{task:?}: {by_lib:?}");
    }
}

#[test]
fn rust_path_in_a_nested_macro_argument_selects_the_test_for_a_change_of_the_module() {
    assert_test_target_selected_by_util_change(
        "#[test]\nfn t() {\n    assert_eq!(vec![Some(basec::util::f())].len(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_string_literal_of_a_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[test]\nfn t() {\n    assert_eq!(\"basec::util::f\", \"basec::util::f\");\n}\n",
    );
}

#[test]
fn rust_field_access_in_a_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "struct S {\n    basec: i32,\n}\n\n#[test]\nfn t() {\n    let s = S { basec: 1 };\n    assert_eq!(s.basec, 1);\n}\n",
    );
}

#[test]
fn rust_local_variable_named_like_a_crate_in_a_macro_does_not_select_the_test_for_a_change_of_the_module(
) {
    assert_test_target_not_selected_by_util_change(
        "#[test]\nfn t() {\n    let basec = 1;\n    assert_eq!(basec, 1);\n}\n",
    );
}

#[test]
fn rust_path_of_an_unknown_crate_in_a_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_test_target_not_selected_by_util_change(
        "#[test]\nfn t() {\n    assert_eq!(nocrate::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_macro_keeps_the_edge_that_the_import_resolves_through_a_re_export() {
    let files = [
        (
            "basec/src/lib.rs",
            "pub mod chain;\npub mod util;\npub use chain::f;\n",
        ),
        ("basec/src/chain.rs", "pub use crate::util::f;\n"),
        (
            "appa/tests/t.rs",
            "use basec::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n    assert_eq!(basec::util::f(), 1);\n}\n",
        ),
    ];
    assert_change_selects(&files, "basec/src/chain.rs", "appa/tests/t.rs");
    assert_change_selects(&files, "basec/src/util.rs", "appa/tests/t.rs");
}

fn assert_selected_in_both_tasks(test_source: &str) {
    let repo = workspace(&[("appa/tests/t.rs", test_source)]);
    let missing: Vec<String> = [
        ("default task", selection(repo.path(), "basec/src/util.rs")),
        ("test task", task_selection(repo.path(), "basec/src/util.rs")),
    ]
    .into_iter()
    .filter(|(_, selected)| !selected.contains("appa/tests/t.rs"))
    .map(|(task, selected)| {
        format!("{task}: change of basec/src/util.rs must select appa/tests/t.rs, selected: {selected:?}")
    })
    .collect();
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

fn assert_not_selected_in_both_tasks(test_source: &str) {
    let repo = workspace(&[("appa/tests/t.rs", test_source)]);
    let default_task = selection(repo.path(), "basec/src/util.rs");
    let test_task = task_selection(repo.path(), "basec/src/util.rs");
    assert!(
        !default_task.contains("appa/tests/t.rs"),
        "default task: must not select appa/tests/t.rs, selected: {default_task:?}"
    );
    assert!(
        !test_task.contains("appa/tests/t.rs"),
        "test task: must not select appa/tests/t.rs, selected: {test_task:?}"
    );
}

#[test]
fn rust_path_in_a_repetition_of_a_macro_rules_body_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! check {\n    ($($x:expr),*) => {\n        $( assert_eq!(basec::util::f(), $x); )*\n    };\n}\n\n\
         #[test]\nfn t() {\n    check!(1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_plus_repetition_with_a_separator_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! check {\n    ($($x:expr),+) => {\n        $( assert_eq!(basec::util::f(), $x) );+\n    };\n}\n\n\
         #[test]\nfn t() {\n    check!(1);\n}\n",
    );
}

#[test]
fn rust_path_in_an_optional_repetition_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! check {\n    ($($x:expr)?) => {\n        $( assert_eq!(basec::util::f(), $x); )?\n    };\n}\n\n\
         #[test]\nfn t() {\n    check!(1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_repetition_that_defines_test_functions_selects_the_test_for_a_change_of_the_module(
) {
    assert_selected_in_both_tasks(
        "macro_rules! cases {\n    ($($n:ident),*) => {\n        $( #[test] fn $n() { assert_eq!(basec::util::f(), 1); } )*\n    };\n}\n\n\
         cases!(one);\n",
    );
}

#[test]
fn rust_path_in_a_repetition_inside_a_repetition_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! check {\n    ($($($x:expr),*);*) => {\n        $( $( assert_eq!(basec::util::f(), $x); )* )*\n    };\n}\n\n\
         #[test]\nfn t() {\n    check!(1, 2; 3);\n}\n",
    );
}

#[test]
fn rust_path_in_a_repetition_inside_a_token_tree_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! check {\n    ($($x:expr),*) => {\n        { let _ = [ $( basec::util::f() + $x ),* ]; }\n    };\n}\n\n\
         #[test]\nfn t() {\n    check!(1);\n}\n",
    );
}

#[test]
fn rust_path_in_a_derive_list_inside_a_repetition_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "macro_rules! make {\n    ($($n:ident),*) => {\n        $( #[derive(basec::util::Derive)] struct $n; )*\n    };\n}\n\n\
         make!(S);\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_path_with_a_leading_double_colon_in_a_macro_argument_selects_the_test_for_a_change_of_the_module(
) {
    assert_selected_in_both_tasks("#[test]\nfn t() {\n    assert_eq!(::basec::util::f(), 1);\n}\n");
}

#[test]
fn rust_path_with_a_leading_double_colon_in_a_macro_rules_body_selects_the_test_for_a_change_of_the_module(
) {
    assert_selected_in_both_tasks(
        "macro_rules! c {\n    () => {\n        ::basec::util::f()\n    };\n}\n\n\
         #[test]\nfn t() {\n    assert_eq!(c!(), 1);\n}\n",
    );
}

#[test]
fn rust_path_after_an_identifier_and_a_double_colon_does_not_select_the_test_for_a_change_of_the_module(
) {
    assert_not_selected_in_both_tasks(
        "#[test]\nfn t() {\n    assert_eq!(other::basec::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_after_a_type_in_angle_brackets_does_not_select_the_test_for_a_change_of_the_module() {
    assert_not_selected_in_both_tasks(
        "struct S;\n\n#[test]\nfn t() {\n    assert_eq!(<S>::basec::util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_after_a_dollar_crate_or_a_metavariable_does_not_select_the_test_for_a_change_of_the_module(
) {
    assert_not_selected_in_both_tasks(
        "macro_rules! c {\n    ($name:ident) => {\n        $crate::basec::util::f() + $name::basec::util::f()\n    };\n}\n\n\
         #[test]\nfn t() {\n    assert_eq!(c!(m), 1);\n}\n",
    );
}

#[test]
fn rust_path_with_a_block_comment_between_segments_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "#[test]\nfn t() {\n    assert_eq!(basec /* c */ :: util :: f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_with_a_line_comment_between_segments_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "#[test]\nfn t() {\n    assert_eq!(basec::\n        // c\n        util::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_with_a_comment_between_segments_outside_a_macro_selects_the_test_for_a_change_of_the_module(
) {
    assert_selected_in_both_tasks(
        "#[test]\nfn t() {\n    let x = basec /* c */ :: util // c\n        :: f();\n    assert_eq!(x, 1);\n}\n",
    );
}

#[test]
fn rust_path_split_by_a_line_break_in_a_macro_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "#[test]\nfn t() {\n    assert_eq!(basec\n        ::util\n        ::f(), 1);\n}\n",
    );
}

#[test]
fn rust_path_with_a_turbofish_in_a_macro_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "#[test]\nfn t() {\n    assert_eq!(basec::util::f::<u8>(), 1);\n}\n",
    );
}

#[test]
fn rust_use_of_a_crate_path_in_an_item_macro_selects_the_test_for_a_change_of_the_module() {
    assert_selected_in_both_tasks(
        "cfg_x! {\n    use basec::util::f;\n}\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
    );
}

#[test]
fn rust_use_of_a_crate_relative_path_in_an_item_macro_selects_the_unit_file() {
    assert_change_selects_both_tasks(
        &[
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit;\n",
            ),
            (
                "appa/src/unit.rs",
                "cfg_x! {\n    use crate::a::f;\n}\n\n#[test]\nfn t() {\n    assert_eq!(f(), 3);\n}\n",
            ),
        ],
        "appa/src/a.rs",
        "appa/src/unit.rs",
    );
}

#[test]
fn rust_use_list_of_a_crate_in_an_item_macro_does_not_select_the_test_for_a_change_of_the_module() {
    assert_not_selected_in_both_tasks(
        "cfg_x! {\n    use basec::{util::f, other};\n}\n\n#[test]\nfn t() {}\n",
    );
}

#[test]
fn rust_local_module_named_like_a_crate_gives_an_edge_to_the_crate_in_a_macro() {
    assert_selected_in_both_tasks(
        "mod basec {\n    pub mod util {\n        pub fn f() -> i32 {\n            1\n        }\n    }\n}\n\n\
         #[test]\nfn t() {\n    assert_eq!(vec![basec::util::f()].len(), 1);\n}\n",
    );
}

fn assert_change_selects_neither_task(overrides: &[(&str, &str)], changed: &str, file: &str) {
    let repo = workspace(overrides);
    let default_task = selection(repo.path(), changed);
    let test_task = task_selection(repo.path(), changed);
    assert!(
        !default_task.contains(file),
        "default task: change of {changed} must not select {file}, selected: {default_task:?}"
    );
    assert!(
        !test_task.contains(file),
        "test task: change of {changed} must not select {file}, selected: {test_task:?}"
    );
}

fn assert_change_selects_both_tasks(overrides: &[(&str, &str)], changed: &str, file: &str) {
    let repo = workspace(overrides);
    let default_task = selection(repo.path(), changed);
    let test_task = task_selection(repo.path(), changed);
    assert!(
        default_task.contains(file),
        "default task: change of {changed} must select {file}, selected: {default_task:?}"
    );
    assert!(
        test_task.contains(file),
        "test task: change of {changed} must select {file}, selected: {test_task:?}"
    );
}

#[test]
fn rust_path_in_a_macro_keeps_the_edge_of_main_when_another_reducer_resolves_the_import() {
    let files = [
        (
            "basec/src/lib.rs",
            "pub mod chain;\npub mod util;\npub use chain::f;\n",
        ),
        ("basec/src/chain.rs", "pub use crate::util::f;\n"),
        (
            "appa/tests/t.rs",
            "use basec::f;\n\n#[test]\nfn t() {\n    macro_rules! c {\n        () => {\n            $( basec::util::f(); )*\n        };\n    }\n    assert_eq!(f(), 1);\n    assert_eq!(::basec::util::f(), 1);\n}\n",
        ),
    ];
    for changed in ["basec/src/chain.rs", "basec/src/util.rs"] {
        let repo = workspace(&files);
        for selected in [
            selection(repo.path(), changed),
            task_selection(repo.path(), changed),
        ] {
            assert!(
                selected.contains("appa/tests/t.rs"),
                "change of {changed} must select appa/tests/t.rs, selected: {selected:?}"
            );
        }
    }
}

const SUITE_USER_WITH_USE: &str = "use crate::helper::h;\n\n#[test]\nfn t() {\n    h();\n}\n";
const SUITE_USER_WITH_PATH: &str = "#[test]\nfn t() {\n    crate::helper::h();\n}\n";
const SUITE_HELPER: &str = "pub fn h() {}\n";

fn suite(dir: &str, user: &'static str) -> Vec<(String, &'static str)> {
    vec![
        (format!("{dir}/main.rs"), "mod helper;\nmod user;\n"),
        (format!("{dir}/helper.rs"), SUITE_HELPER),
        (format!("{dir}/user.rs"), user),
    ]
}

fn with_files<'a>(files: &'a [(String, &'static str)]) -> Vec<(&'a str, &'a str)> {
    files
        .iter()
        .map(|(path, content)| (path.as_str(), *content))
        .collect()
}

const HUB_FILES: [(&str, &str); 5] = [
    (
        "appa/src/lib.rs",
        "pub mod a;\npub mod helper;\npub mod hub;\nmod unit;\n",
    ),
    (
        "appa/src/hub/mod.rs",
        "mod left;\nmod right;\npub use self::left::L;\npub use self::right::R;\npub struct D;\n",
    ),
    ("appa/src/hub/left.rs", "pub struct L;\n"),
    ("appa/src/hub/right.rs", "pub struct R;\n"),
    ("appa/src/unit.rs", ""),
];

const WRAPPED_USE: &str = "macro_rules! wrap {\n    ($($i:item)*) => { $($i)* };\n}\n\nwrap! {\n    use crate::hub::L;\n}\n\n#[test]\nfn t() {}\n";

fn hub_selections(
    unit_source: &str,
    hub_mod_source: Option<&str>,
    changed: &str,
) -> [(&'static str, BTreeSet<String>); 2] {
    let mut files: Vec<(&str, &str)> = HUB_FILES.to_vec();
    for entry in &mut files {
        if entry.0 == "appa/src/unit.rs" {
            entry.1 = unit_source;
        }
        if let (Some(source), "appa/src/hub/mod.rs") = (hub_mod_source, entry.0) {
            entry.1 = source;
        }
    }
    let repo = workspace(&files);
    [
        ("default", selection(repo.path(), changed)),
        ("test", task_selection(repo.path(), changed)),
    ]
}

fn assert_hub_selection(
    unit_source: &str,
    hub_mod_source: Option<&str>,
    changed: &str,
    expected: bool,
) {
    let failures: Vec<String> = hub_selections(unit_source, hub_mod_source, changed)
        .into_iter()
        .filter(|(_, selected)| selected.contains("appa/src/unit.rs") != expected)
        .map(|(task, selected)| format!("task {task}: selected {selected:?}"))
        .collect();
    assert!(
        failures.is_empty(),
        "change of {changed}, expected unit.rs selected = {expected}: {failures:#?}"
    );
}

#[test]
fn rust_use_in_an_item_macro_selects_the_unit_for_a_change_of_the_file_that_names_the_item() {
    assert_hub_selection(WRAPPED_USE, None, "appa/src/hub/left.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_does_not_select_the_unit_for_a_change_of_a_sibling_of_the_item() {
    assert_hub_selection(WRAPPED_USE, None, "appa/src/hub/right.rs", false);
}

#[test]
fn rust_use_in_an_item_macro_does_not_select_the_unit_for_a_change_of_the_hub_that_only_re_exports()
{
    assert_hub_selection(WRAPPED_USE, None, "appa/src/hub/mod.rs", false);
}

#[test]
fn rust_use_in_an_item_macro_of_an_item_that_the_hub_defines_selects_the_unit_for_a_change_of_the_hub(
) {
    let unit = WRAPPED_USE.replace("crate::hub::L", "crate::hub::D");
    assert_hub_selection(&unit, None, "appa/src/hub/mod.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_through_a_re_export_in_a_macro_selects_the_unit_for_a_change_of_the_source(
) {
    let hub = "wrap! {\n    mod left;\n    pub use self::left::L;\n}\nmod right;\npub use self::right::R;\n";
    assert_hub_selection(WRAPPED_USE, Some(hub), "appa/src/hub/left.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_that_main_resolves_through_a_top_level_use_keeps_the_edge_to_the_hub()
{
    let unit = format!("use crate::hub::R;\n\n{WRAPPED_USE}");
    assert_hub_selection(&unit, None, "appa/src/hub/mod.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_that_main_resolves_through_a_path_in_a_function_keeps_the_edge_to_the_hub(
) {
    let unit =
        format!("fn f() -> usize {{\n    let _ = crate::hub::R;\n    0\n}}\n\n{WRAPPED_USE}");
    assert_hub_selection(&unit, None, "appa/src/hub/mod.rs", true);
}

#[test]
fn rust_path_in_a_macro_argument_that_is_not_an_item_list_adds_no_edge() {
    let unit = "#[test]\nfn t() {\n    assert_eq!(crate::a::f(), 3);\n}\n";
    assert_hub_selection(unit, None, "appa/src/a.rs", false);
}

#[test]
fn rust_use_in_an_item_macro_of_a_missing_item_adds_no_edge() {
    let unit = WRAPPED_USE.replace("crate::hub::L", "crate::hub::Missing");
    assert_hub_selection(&unit, None, "appa/src/hub/left.rs", false);
}

fn unit_selection(files: &[(&str, &str)], changed: &str, file: &str, expected: bool) {
    let repo = workspace(files);
    let failures: Vec<String> = [
        ("default", selection(repo.path(), changed)),
        ("test", task_selection(repo.path(), changed)),
    ]
    .into_iter()
    .filter(|(_, selected)| selected.contains(file) != expected)
    .map(|(task, selected)| format!("task {task}: selected {selected:?}"))
    .collect();
    assert!(
        failures.is_empty(),
        "change of {changed}, expected {file} selected = {expected}: {failures:#?}"
    );
}

const MACRO_UNIT: &str = "cfg_x! {\n    use crate::P;\n}\n\n#[test]\nfn t() {}\n";

fn macro_unit(path: &str) -> String {
    MACRO_UNIT.replace("crate::P", path)
}

#[test]
fn rust_use_in_an_item_macro_of_a_path_attribute_module_selects_the_unit_for_a_change_of_its_file()
{
    let unit = macro_unit("crate::b::f");
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\n#[path = \"other/impl_b.rs\"]\npub mod b;\nmod unit;\n",
        ),
        (
            "appa/src/other/impl_b.rs",
            "pub fn f() -> i32 {\n    4\n}\n",
        ),
        ("appa/src/unit.rs", unit.as_str()),
    ];
    unit_selection(&files, "appa/src/other/impl_b.rs", "appa/src/unit.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_of_a_path_attribute_module_keeps_the_literal_file_first() {
    let unit = macro_unit("crate::a::f");
    let files = [
        (
            "appa/src/lib.rs",
            "#[path = \"other/impl_a.rs\"]\npub mod a;\npub mod helper;\nmod unit;\n",
        ),
        (
            "appa/src/other/impl_a.rs",
            "pub fn f() -> i32 {\n    4\n}\n",
        ),
        ("appa/src/unit.rs", unit.as_str()),
    ];
    unit_selection(&files, "appa/src/a.rs", "appa/src/unit.rs", true);
    unit_selection(&files, "appa/src/other/impl_a.rs", "appa/src/unit.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_of_an_item_that_the_parent_re_exports_selects_the_unit() {
    let unit = macro_unit("super::Item");
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\npub mod p;\n",
        ),
        (
            "appa/src/p/mod.rs",
            "mod sib;\npub use sib::Item;\nmod unit;\n",
        ),
        ("appa/src/p/sib.rs", "pub struct Item;\n"),
        ("appa/src/p/unit.rs", unit.as_str()),
    ];
    unit_selection(&files, "appa/src/p/sib.rs", "appa/src/p/unit.rs", true);
}

#[test]
fn rust_use_in_an_item_macro_through_a_hub_with_a_glob_of_super_selects_the_unit() {
    let unit = macro_unit("crate::p::hub::Item");
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\npub mod p;\nmod unit;\n",
        ),
        (
            "appa/src/p/mod.rs",
            "pub mod hub;\nmod sib;\npub use sib::Item;\n",
        ),
        ("appa/src/p/hub.rs", "pub use super::*;\n"),
        ("appa/src/p/sib.rs", "pub struct Item;\n"),
        ("appa/src/unit.rs", unit.as_str()),
    ];
    unit_selection(&files, "appa/src/p/sib.rs", "appa/src/unit.rs", true);
}

fn selection_within(root: &Path, changed: &str, seconds: u64) -> BTreeSet<String> {
    selection_within_task(root, changed, seconds, &["--task", "test"])
        .unwrap_or_else(|e| panic!("{e}"))
}

fn selection_within_task(
    root: &Path,
    changed: &str,
    seconds: u64,
    task: &[&str],
) -> Result<BTreeSet<String>, String> {
    let out_path = root.join("selection.out");
    let out = std::fs::File::create(&out_path).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(task)
        .args(["--changed", changed])
        .current_dir(root)
        .stdout(out)
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn soll binary");
    let start = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            if !status.success() {
                return Err(format!("soll exited with {status}"));
            }
            break;
        }
        if start.elapsed().as_secs() >= seconds {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "soll did not finish within {seconds} s for {changed}"
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    Ok(value["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect())
}

fn owned_files(files: Vec<(String, String)>) -> TempDir {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_ref()))
        .collect();
    workspace(&borrowed)
}

fn module_lines(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("pub mod {name};\n"))
        .collect()
}

#[test]
fn rust_use_of_a_crate_module_in_a_test_target_selects_the_module_file_user_for_a_change_of_the_module(
) {
    let files = suite("appa/tests/suite", SUITE_USER_WITH_USE);
    assert_change_selects_both_tasks(
        &with_files(&files),
        "appa/tests/suite/helper.rs",
        "appa/tests/suite/user.rs",
    );
}

#[test]
fn rust_crate_path_in_a_test_target_selects_the_module_file_user_for_a_change_of_the_module() {
    let files = suite("appa/tests/suite", SUITE_USER_WITH_PATH);
    assert_change_selects_both_tasks(
        &with_files(&files),
        "appa/tests/suite/helper.rs",
        "appa/tests/suite/user.rs",
    );
}

#[test]
fn rust_crate_path_in_a_test_target_keeps_the_edge_of_main_to_the_module_of_src() {
    for user in [SUITE_USER_WITH_USE, SUITE_USER_WITH_PATH] {
        let files = suite("appa/tests/suite", user);
        assert_change_selects_both_tasks(
            &with_files(&files),
            "appa/src/helper.rs",
            "appa/tests/suite/user.rs",
        );
    }
}

#[test]
fn rust_crate_path_in_a_test_target_selects_the_user_of_a_mod_rs_module() {
    let overrides = [
        ("appa/tests/suite/main.rs", "mod helper;\nmod user;\n"),
        ("appa/tests/suite/helper/mod.rs", SUITE_HELPER),
        ("appa/tests/suite/user.rs", SUITE_USER_WITH_USE),
    ];
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/suite/helper/mod.rs",
        "appa/tests/suite/user.rs",
    );
}

#[test]
fn rust_crate_path_in_a_test_target_selects_the_user_of_a_module_in_a_nested_folder() {
    let overrides = [
        ("appa/tests/suite/main.rs", "mod net;\nmod user;\n"),
        ("appa/tests/suite/net/mod.rs", "pub mod helper;\n"),
        ("appa/tests/suite/net/helper.rs", SUITE_HELPER),
        (
            "appa/tests/suite/user.rs",
            "use crate::net::helper::h;\n\n#[test]\nfn t() {\n    h();\n}\n",
        ),
    ];
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/suite/net/helper.rs",
        "appa/tests/suite/user.rs",
    );
}

#[test]
fn rust_crate_path_in_a_test_target_selects_only_the_user_in_the_target_of_the_module() {
    let mut files = suite("appa/tests/one", SUITE_USER_WITH_USE);
    files.extend(suite("appa/tests/two", SUITE_USER_WITH_PATH));
    let overrides = with_files(&files);
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/one/helper.rs",
        "appa/tests/one/user.rs",
    );
    assert_change_selects_neither_task(
        &overrides,
        "appa/tests/one/helper.rs",
        "appa/tests/two/user.rs",
    );
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/two/helper.rs",
        "appa/tests/two/user.rs",
    );
    assert_change_selects_neither_task(
        &overrides,
        "appa/tests/two/helper.rs",
        "appa/tests/one/user.rs",
    );
}

#[test]
fn rust_crate_path_in_an_example_or_a_bench_selects_the_user_for_a_change_of_the_module() {
    for dir in ["appa/examples/demo", "appa/benches/speed"] {
        let files = suite(dir, SUITE_USER_WITH_USE);
        assert_change_selects_both_tasks(
            &with_files(&files),
            &format!("{dir}/helper.rs"),
            &format!("{dir}/user.rs"),
        );
    }
}

#[test]
fn rust_crate_path_in_a_test_file_selects_the_file_for_a_change_of_a_declared_module_file() {
    let overrides = [
        (
            "appa/tests/feature.rs",
            "mod helper;\nuse crate::helper::h;\n\n#[test]\nfn t() {\n    h();\n}\n",
        ),
        ("appa/tests/helper.rs", SUITE_HELPER),
    ];
    assert_change_selects_both_tasks(&overrides, "appa/tests/helper.rs", "appa/tests/feature.rs");
}

const GADGET_USER: &str = "use crate::gadget::g;\n\n#[test]\nfn t() {\n    g();\n}\n";
const GADGET_FILE: &str = "pub fn g() {}\n";

#[test]
fn rust_use_through_a_path_attribute_module_and_a_target_with_the_same_module_name() {
    let overrides = [
        ("appa/tests/one/main.rs", "mod gadget;\nmod user;\n"),
        ("appa/tests/one/gadget.rs", GADGET_FILE),
        ("appa/tests/one/user.rs", GADGET_USER),
        (
            "appa/tests/two/main.rs",
            "#[path = \"parts/gadget.rs\"]\nmod gadget;\nmod user;\n",
        ),
        ("appa/tests/two/parts/gadget.rs", GADGET_FILE),
        ("appa/tests/two/user.rs", GADGET_USER),
    ];
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/one/gadget.rs",
        "appa/tests/one/user.rs",
    );
    assert_change_selects_neither_task(
        &overrides,
        "appa/tests/one/gadget.rs",
        "appa/tests/two/user.rs",
    );
    assert_change_selects_both_tasks(
        &overrides,
        "appa/tests/two/parts/gadget.rs",
        "appa/tests/two/user.rs",
    );
    assert_change_selects_neither_task(
        &overrides,
        "appa/tests/two/parts/gadget.rs",
        "appa/tests/one/user.rs",
    );
}

#[test]
fn rust_crate_paths_below_one_module_name_in_two_targets_keep_the_edge_to_each_nested_module() {
    let overrides = [
        (
            "appa/tests/one.rs",
            "mod common;\n#[path = \"a/h.rs\"]\nmod h;\n",
        ),
        (
            "appa/tests/two.rs",
            "mod common;\n#[path = \"b/h.rs\"]\nmod h;\n",
        ),
        ("appa/tests/a/h.rs", "#[path = \"sa.rs\"]\npub mod sub;\n"),
        ("appa/tests/a/sa.rs", ""),
        ("appa/tests/b/h.rs", ""),
        ("appa/tests/common/mod.rs", "pub mod u;\n"),
        (
            "appa/tests/common/u.rs",
            "use crate::h::sub;\nuse crate::h::other;\n",
        ),
    ];
    let repo = workspace(&overrides);
    let mut targets = edge_targets(repo.path(), "appa/tests/common/u.rs");
    targets.retain(|target| target.ends_with(".rs"));
    targets.sort();
    assert_eq!(
        targets,
        [
            "appa/tests/a/h.rs",
            "appa/tests/a/sa.rs",
            "appa/tests/b/h.rs"
        ],
        "edges of appa/tests/common/u.rs"
    );
}

const VARIANT_TARGETS: [(&str, &str); 6] = [
    (
        "appa/tests/one.rs",
        "mod common;\n#[path = \"a/h.rs\"]\nmod h;\n",
    ),
    (
        "appa/tests/two.rs",
        "mod common;\n#[path = \"b/h.rs\"]\nmod h;\n",
    ),
    ("appa/tests/a/h.rs", "#[path = \"sa.rs\"]\npub mod sub;\n"),
    ("appa/tests/a/sa.rs", "#[path = \"e.rs\"]\npub mod E;\n"),
    ("appa/tests/a/e.rs", ""),
    ("appa/tests/b/h.rs", ""),
];

fn variant_targets(user: &'static str, extra: &[(&'static str, &'static str)]) -> Vec<String> {
    let mut overrides: Vec<(&str, &str)> = VARIANT_TARGETS.to_vec();
    overrides.push(("appa/tests/common/mod.rs", "pub mod u;\n"));
    overrides.push(("appa/tests/common/u.rs", user));
    overrides.extend_from_slice(extra);
    let repo = workspace(&overrides);
    let mut targets = edge_targets(repo.path(), "appa/tests/common/u.rs");
    targets.retain(|target| target.ends_with(".rs"));
    targets
}

#[test]
fn rust_enum_variant_paths_below_a_nested_module_in_two_targets_keep_the_edge_to_each_module() {
    let user = "use crate::h::sub::Other::V;\nuse crate::h::sub::Third::W;\n";
    let mut targets = variant_targets(user, &[]);
    targets.sort();
    assert_eq!(
        targets,
        ["appa/tests/a/sa.rs", "appa/tests/b/h.rs"],
        "edges of appa/tests/common/u.rs"
    );
}

#[test]
fn rust_enum_variant_paths_through_a_name_that_one_target_declares_keep_the_edge_to_its_file() {
    let user = "use crate::h::sub::E::V;\nuse crate::h::sub::Other::V;\n";
    let mut targets = variant_targets(user, &[]);
    targets.sort();
    assert_eq!(
        targets,
        [
            "appa/tests/a/e.rs",
            "appa/tests/a/sa.rs",
            "appa/tests/b/h.rs"
        ],
        "edges of appa/tests/common/u.rs"
    );
}

#[test]
fn rust_enum_variant_path_that_the_library_resolves_keeps_the_edge_of_main() {
    let user = "use crate::h::sub::Other::V;\n";
    let extra = [
        ("appa/src/lib.rs", "pub mod h;\npub mod helper;\n"),
        ("appa/src/h.rs", "pub mod sub;\n"),
        ("appa/src/h/sub.rs", "pub enum Other {\n    V,\n}\n"),
    ];
    let targets = variant_targets(user, &extra);
    assert_eq!(
        targets,
        ["appa/src/h/sub.rs"],
        "edges of appa/tests/common/u.rs"
    );
}

#[test]
fn rust_crate_path_in_a_test_target_lists_the_edge_of_main_before_the_edge_of_the_target() {
    let files = suite("appa/tests/suite", SUITE_USER_WITH_USE);
    let repo = workspace(&with_files(&files));
    let targets = edge_targets(repo.path(), "appa/tests/suite/user.rs");
    assert_eq!(
        targets,
        ["appa/src/helper.rs", "appa/tests/suite/helper.rs"],
        "edges of appa/tests/suite/user.rs"
    );
}

#[test]
fn rust_crate_path_in_a_target_of_an_excluded_package_keeps_the_edge_of_main_and_adds_the_edge_of_the_target(
) {
    let mut files = suite("extra/tests/suite", SUITE_USER_WITH_USE);
    files.push(("extra/Cargo.toml".to_string(), EXCLUDED_MANIFEST));
    files.push(("extra/src/lib.rs".to_string(), "pub mod helper;\n"));
    files.push((
        "extra/src/helper.rs".to_string(),
        "pub fn h() -> i32 {\n    2\n}\n",
    ));
    let mut overrides = with_files(&files);
    overrides.push((
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"basec\", \"appa\"]\nexclude = [\"extra\"]\n",
    ));
    let repo = workspace(&overrides);
    let targets = edge_targets(repo.path(), "extra/tests/suite/user.rs");
    assert_eq!(
        targets,
        ["extra/src/helper.rs", "extra/tests/suite/helper.rs"],
        "edges of extra/tests/suite/user.rs"
    );
}

const SHARED_ROOT_FORMS: [(&str, Option<&str>); 3] = [
    (
        "excluded",
        Some("[workspace]\nresolver = \"2\"\nmembers = [\"m\"]\nexclude = [\"x\"]\n"),
    ),
    (
        "not a member",
        Some("[workspace]\nresolver = \"2\"\nmembers = [\"m\"]\n"),
    ),
    ("no workspace", None),
];

fn shared_root_repo(root_manifest: Option<&str>, inner: &str, outer_lib_path: bool) -> TempDir {
    let mut files: Vec<(String, String)> = Vec::new();
    for package in ["x".to_string(), format!("x/{inner}")] {
        for (path, content) in suite(&format!("{package}/tests/suite"), SUITE_USER_WITH_USE) {
            files.push((path, content.to_string()));
        }
    }
    let outer_manifest = if outer_lib_path {
        format!(
            "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"{inner}/src/lib.rs\"\n"
        )
    } else {
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_string()
    };
    files.push(("x/Cargo.toml".to_string(), outer_manifest));
    if !outer_lib_path {
        files.push(("x/src/lib.rs".to_string(), "pub fn x() {}\n".to_string()));
    }
    files.push((
        format!("x/{inner}/Cargo.toml"),
        "[package]\nname = \"inner\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_string(),
    ));
    files.push((
        format!("x/{inner}/src/lib.rs"),
        "pub fn inner() {}\n".to_string(),
    ));
    files.push((
        "m/Cargo.toml".to_string(),
        "[package]\nname = \"m\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_string(),
    ));
    files.push(("m/src/lib.rs".to_string(), "pub fn m() {}\n".to_string()));
    if let Some(manifest) = root_manifest {
        files.push(("Cargo.toml".to_string(), manifest.to_string()));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_ref()))
        .collect();
    repo_of(&refs)
}

fn assert_shared_root_edges(inner: &str, outer_lib_path: bool) {
    let mut failures: Vec<String> = Vec::new();
    for (form, root_manifest) in SHARED_ROOT_FORMS {
        let repo = shared_root_repo(root_manifest, inner, outer_lib_path);
        for package in ["x".to_string(), format!("x/{inner}")] {
            let user = format!("{package}/tests/suite/user.rs");
            let helper = format!("{package}/tests/suite/helper.rs");
            let targets = edge_targets(repo.path(), &user);
            if !targets.contains(&helper) {
                failures.push(format!("{form}: edges of {user}: {targets:?}"));
            }
            for task in [Some("test"), None] {
                let selected = selection_for_task(repo.path(), &helper, task);
                if !selected.contains(&user) {
                    failures.push(format!(
                        "{form}, task {task:?}: change of {helper} selects {selected:?}"
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn rust_crate_path_in_two_packages_with_one_crate_root_gets_the_target_edge_in_both_with_an_inner_folder_y(
) {
    assert_shared_root_edges("y", true);
}

#[test]
fn rust_crate_path_in_two_packages_with_one_crate_root_gets_the_target_edge_in_both_with_an_inner_folder_a(
) {
    assert_shared_root_edges("a", true);
}

#[test]
fn rust_crate_path_in_two_packages_with_own_crate_roots_gets_the_target_edge_in_both() {
    assert_shared_root_edges("y", false);
}

const EXCLUDED_MANIFEST: &str =
    "[package]\nname = \"extra\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const BOTH_RULES_OVERRIDES: [(&str, &str); 7] = [
    (
        "appa/src/lib.rs",
        "#[cfg(unix)]\n#[path = \"sys_u.rs\"]\nmod sys;\n#[cfg(windows)]\n#[path = \"sys_w.rs\"]\nmod sys;\n\
         mod uses;\npub mod a;\npub mod helper;\n",
    ),
    ("appa/src/sys_u.rs", "pub fn x() {}\n"),
    ("appa/src/sys_w.rs", "pub fn x() {}\n"),
    ("appa/src/uses.rs", "use crate::sys::x;\npub fn u() {\n    x();\n}\n"),
    (
        "appa/tests/suite/main.rs",
        "#[path = \"ext\"]\nmod outer {\n    pub mod b;\n}\nmod uses;\n",
    ),
    ("appa/tests/suite/ext/b.rs", "pub fn x() {}\n"),
    (
        "appa/tests/suite/uses.rs",
        "use crate::outer::b::x;\n#[test]\nfn t() {\n    x();\n}\n",
    ),
];

#[test]
fn rust_cfg_variants_of_the_library_and_an_inline_module_with_a_path_in_a_target_select_their_users(
) {
    assert_change_selects_both_tasks(
        &BOTH_RULES_OVERRIDES,
        "appa/src/sys_u.rs",
        "appa/src/uses.rs",
    );
    assert_change_selects_both_tasks(
        &BOTH_RULES_OVERRIDES,
        "appa/src/sys_w.rs",
        "appa/src/uses.rs",
    );
    assert_change_selects_both_tasks(
        &BOTH_RULES_OVERRIDES,
        "appa/tests/suite/ext/b.rs",
        "appa/tests/suite/uses.rs",
    );
    assert_change_selects_neither_task(
        &BOTH_RULES_OVERRIDES,
        "appa/tests/suite/ext/b.rs",
        "appa/src/uses.rs",
    );
}

#[test]
fn rust_globs_that_glob_each_other_in_an_item_macro_import_finish_and_select_the_defining_file() {
    let names: Vec<String> = (0..9).map(|i| format!("m{i}")).collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            format!(
                "pub mod a;\npub mod helper;\nmod unit;\n{}",
                module_lines(&names)
            ),
        ),
        (
            "appa/src/unit.rs".to_string(),
            macro_unit("crate::m0::Found").replace(
                "use crate::m0::Found;",
                "use crate::m0::Found;\n    use crate::m0::Missing;",
            ),
        ),
    ];
    for name in &names {
        let mut body: String = names
            .iter()
            .filter(|other| *other != name)
            .map(|other| format!("pub use crate::{other}::*;\n"))
            .collect();
        if name == "m8" {
            body.push_str("pub struct Found;\n");
        }
        files.push((format!("appa/src/{name}.rs"), body));
    }
    let repo = owned_files(files);
    let selected = selection_within(repo.path(), "appa/src/m8.rs", 20);
    assert!(
        selected.contains("appa/src/unit.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_prelude_glob_that_every_module_uses_in_an_item_macro_import_finishes() {
    let count = 30;
    let names: Vec<String> = (0..count).map(|i| format!("m{i}")).collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            format!(
                "pub mod a;\npub mod helper;\npub mod prelude;\nmod unit;\n{}",
                module_lines(&names)
            ),
        ),
        (
            "appa/src/prelude.rs".to_string(),
            names
                .iter()
                .map(|name| format!("pub use crate::{name}::*;\n"))
                .collect(),
        ),
        (
            "appa/src/unit.rs".to_string(),
            macro_unit(&format!("crate::prelude::S{}", count - 1)).replace(
                "}\n\n#[test]",
                "    use crate::prelude::Missing;\n}\n\n#[test]",
            ),
        ),
    ];
    for (index, name) in names.iter().enumerate() {
        files.push((
            format!("appa/src/{name}.rs"),
            format!("use crate::prelude::*;\npub struct S{index};\n"),
        ));
    }
    let repo = owned_files(files);
    let changed = format!("appa/src/m{}.rs", count - 1);
    let selected = selection_within(repo.path(), &changed, 20);
    assert!(
        selected.contains("appa/src/unit.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_layers_of_globs_in_an_item_macro_import_finish_and_select_the_defining_file() {
    let (layers, width) = (8, 5);
    let mut names = Vec::new();
    for layer in 0..layers {
        for index in 0..width {
            names.push(format!("l{layer}_{index}"));
        }
    }
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            format!(
                "pub mod a;\npub mod helper;\npub mod r;\nmod unit;\n{}",
                module_lines(&names)
            ),
        ),
        (
            "appa/src/r.rs".to_string(),
            (0..width)
                .map(|i| format!("pub use crate::l0_{i}::*;\n"))
                .collect(),
        ),
        ("appa/src/unit.rs".to_string(), macro_unit("crate::r::Z")),
    ];
    for layer in 0..layers {
        for index in 0..width {
            let body = if layer + 1 < layers {
                (0..width)
                    .map(|j| format!("pub use crate::l{}_{j}::*;\n", layer + 1))
                    .collect()
            } else if index == width - 1 {
                "pub struct Z;\n".to_string()
            } else {
                String::new()
            };
            files.push((format!("appa/src/l{layer}_{index}.rs"), body));
        }
    }
    let repo = owned_files(files);
    let changed = format!("appa/src/l{}_{}.rs", layers - 1, width - 1);
    let selected = selection_within(repo.path(), &changed, 20);
    assert!(
        selected.contains("appa/src/unit.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_many_files_with_item_macro_imports_of_one_module_finish() {
    let count = 800;
    let names: Vec<String> = (0..count).map(|i| format!("f{i}")).collect();
    let uses: String = (0..20)
        .map(|j| format!("    use crate::a::x{j};\n"))
        .collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            "pub mod a;\npub mod helper;\npub mod u;\n".to_string(),
        ),
        ("appa/src/u/mod.rs".to_string(), module_lines(&names)),
        (
            "appa/src/a.rs".to_string(),
            format!(
                "{}{}",
                (0..20)
                    .map(|j| format!("pub fn x{j}() {{}}\n"))
                    .collect::<String>(),
                "pub fn pad() {}\n".repeat(500)
            ),
        ),
    ];
    for name in &names {
        files.push((
            format!("appa/src/u/{name}.rs"),
            format!("cfg_x! {{\n{uses}}}\n"),
        ));
    }
    let repo = owned_files(files);
    let selected = selection_within(repo.path(), "appa/src/a.rs", 20);
    assert!(
        selected.contains("appa/src/u/f0.rs"),
        "selected: {} files",
        selected.len()
    );
}

#[test]
fn rust_use_list_that_nests_20000_levels_does_not_overflow_the_stack() {
    let levels = 20_000;
    let hub = format!(
        "pub use a::{}C{};\n",
        "{b::".repeat(levels),
        "}".repeat(levels)
    );
    let unit = macro_unit("crate::hub::Missing");
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\npub mod hub;\nmod unit;\n",
        ),
        ("appa/src/hub.rs", hub.as_str()),
        ("appa/src/unit.rs", unit.as_str()),
    ];
    let repo = workspace(&files);
    let selected = selection_within(repo.path(), "appa/src/a.rs", 60);
    assert!(
        !selected.contains("appa/src/unit.rs"),
        "selected: {selected:?}"
    );
}

#[test]
fn rust_use_inside_quote_and_stringify_adds_no_edge() {
    for body in [
        "pub fn x() {\n    quote! { use crate::a::f; };\n}\n",
        "pub fn x() {\n    quote! { fn z() { crate::a::f(); } };\n}\n",
        "pub fn x() {\n    stringify! { use crate::a::f; };\n}\n",
        "pub fn x() {\n    quote::quote! { use crate::a::f; };\n}\n",
    ] {
        let files = [
            (
                "appa/src/lib.rs",
                "pub mod a;\npub mod helper;\nmod unit;\n",
            ),
            ("appa/src/unit.rs", body),
        ];
        unit_selection(&files, "appa/src/a.rs", "appa/src/unit.rs", false);
    }
}

#[test]
fn rust_use_in_an_item_macro_next_to_a_quote_still_adds_the_edge() {
    let unit = "cfg_x! {\n    use crate::a::f;\n}\n\npub fn x() {\n    quote! { use crate::helper::h; };\n}\n";
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod unit;\n",
        ),
        ("appa/src/unit.rs", unit),
    ];
    unit_selection(&files, "appa/src/a.rs", "appa/src/unit.rs", true);
    unit_selection(&files, "appa/src/helper.rs", "appa/src/unit.rs", false);
}

#[test]
fn rust_item_macro_argument_above_the_limit_gives_a_visible_warning() {
    let big = format!("cfg_x! {{\n{}}}\n", "    use crate::a::f;\n".repeat(14_000));
    let small = format!("cfg_x! {{\n{}}}\n", "    use crate::a::f;\n".repeat(100));
    let files = [
        (
            "appa/src/lib.rs",
            "pub mod a;\npub mod helper;\nmod unit;\n",
        ),
        ("appa/src/unit.rs", big.as_str()),
    ];
    let repo = workspace(&files);
    let value = envelope(
        repo.path(),
        &["affected", "--task", "test", "--changed", "appa/src/a.rs"],
    );
    let text = value["errors"].to_string();
    assert!(
        text.contains("above 262144 bytes were not scanned"),
        "errors: {text}"
    );
    let small_files = [files[0], ("appa/src/unit.rs", small.as_str())];
    let repo = workspace(&small_files);
    let value = envelope(
        repo.path(),
        &["affected", "--task", "test", "--changed", "appa/src/a.rs"],
    );
    let text = value["errors"].to_string();
    assert!(!text.contains("were not scanned"), "errors: {text}");
}

fn assert_selected_within_on_both_tasks(
    files: Vec<(String, String)>,
    changed: &str,
    expected: &[&str],
    seconds: u64,
) {
    let repo = owned_files(files);
    let mut failures: Vec<String> = Vec::new();
    for (name, task) in [("default", &[][..]), ("test", &["--task", "test"][..])] {
        match selection_within_task(repo.path(), changed, seconds, task) {
            Err(error) => failures.push(format!("task {name}: {error}")),
            Ok(selected) => failures.extend(
                expected
                    .iter()
                    .filter(|file| !selected.contains(**file))
                    .map(|file| format!("task {name}: {file} is not selected")),
            ),
        }
    }
    assert!(failures.is_empty(), "change of {changed}: {failures:#?}");
}

fn assert_selected_with_small_stack(files: Vec<(String, String)>, changed: &str, expected: &str) {
    let repo = owned_files(files);
    let mut failures: Vec<String> = Vec::new();
    for (name, task) in [("default", &[][..]), ("test", &["--task", "test"][..])] {
        let output = Command::new("sh")
            .arg("-c")
            .arg(format!("ulimit -s {STACK_KIB} && exec \"$0\" \"$@\""))
            .arg(env!("CARGO_BIN_EXE_soll"))
            .arg("affected")
            .args(task)
            .args(["--changed", changed])
            .current_dir(repo.path())
            .output()
            .expect("spawn soll binary");
        if !output.status.success() {
            failures.push(format!("task {name}: soll exited with {}", output.status));
            continue;
        }
        let value: serde_json::Value =
            serde_json::from_slice(&output.stdout).expect("soll output is JSON");
        let selected = value["data"]["files"].to_string();
        if !selected.contains(expected) {
            failures.push(format!("task {name}: {expected} is not selected"));
        }
    }
    assert!(failures.is_empty(), "change of {changed}: {failures:#?}");
}

#[test]
fn rust_chain_of_aliases_in_one_hub_does_not_overflow_the_stack() {
    let depth = ALIAS_DEPTH;
    let mut hub = format!("pub struct Z;\npub use self::Z as A{depth};\n");
    for index in 0..depth {
        hub.push_str(&format!("pub use self::A{} as A{index};\n", index + 1));
    }
    let files = vec![
        (
            "appa/src/lib.rs".to_string(),
            "pub mod a;\npub mod helper;\npub mod hub;\nmod unit;\n".to_string(),
        ),
        ("appa/src/hub.rs".to_string(), hub),
        ("appa/src/unit.rs".to_string(), macro_unit("crate::hub::A0")),
    ];
    assert_selected_with_small_stack(files, "appa/src/hub.rs", "appa/src/unit.rs");
}

const ALIAS_DEPTH: usize = 600;
const CHAIN_DEPTH: usize = 600;
const STACK_KIB: u32 = 512;
const GLOB_COUNT: usize = 450;
const MISS_COUNT: usize = 100;

#[test]
fn rust_chain_of_files_that_re_export_one_item_does_not_overflow_the_stack() {
    let depth = CHAIN_DEPTH;
    let names: Vec<String> = (0..=depth).map(|i| format!("c{i}")).collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            format!(
                "pub mod a;\npub mod helper;\nmod unit;\n{}",
                module_lines(&names)
            ),
        ),
        ("appa/src/unit.rs".to_string(), macro_unit("crate::c0::X")),
        (
            format!("appa/src/c{depth}.rs"),
            "pub struct X;\n".to_string(),
        ),
    ];
    for index in 0..depth {
        files.push((
            format!("appa/src/c{index}.rs"),
            format!("pub use crate::c{}::X;\n", index + 1),
        ));
    }
    let changed = format!("appa/src/c{depth}.rs");
    assert_selected_with_small_stack(files, &changed, "appa/src/unit.rs");
}

#[test]
fn rust_hub_of_globs_with_many_importers_of_distinct_names_finishes() {
    let count = GLOB_COUNT;
    let modules: Vec<String> = (0..count).map(|i| format!("a{i}")).collect();
    let importers: Vec<String> = (0..count).map(|i| format!("f{i}")).collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            "pub mod a;\npub mod helper;\npub mod hub;\npub mod m;\npub mod u;\n".to_string(),
        ),
        (
            "appa/src/hub.rs".to_string(),
            modules
                .iter()
                .map(|name| format!("pub use crate::m::{name}::*;\n"))
                .collect(),
        ),
        ("appa/src/m/mod.rs".to_string(), module_lines(&modules)),
        ("appa/src/u/mod.rs".to_string(), module_lines(&importers)),
    ];
    for index in 0..count {
        files.push((
            format!("appa/src/m/a{index}.rs"),
            format!("pub struct X{index};\n"),
        ));
        files.push((
            format!("appa/src/u/f{index}.rs"),
            format!("cfg_x! {{ use crate::hub::X{index}; }}\n"),
        ));
    }
    let last = count - 1;
    assert_selected_within_on_both_tasks(
        files,
        &format!("appa/src/m/a{last}.rs"),
        &[&format!("appa/src/u/f{last}.rs")],
        GLOB_SECONDS,
    );
}

const GLOB_SECONDS: u64 = 20;

#[test]
fn rust_prelude_of_globs_with_many_distinct_missing_names_finishes() {
    let width = 300;
    let names: Vec<String> = (0..width).map(|i| format!("m{i}")).collect();
    let uses: String = (0..MISS_COUNT)
        .map(|i| format!("    use crate::prelude::Q{i};\n"))
        .collect();
    let mut files = vec![
        (
            "appa/src/lib.rs".to_string(),
            format!(
                "pub mod a;\npub mod helper;\npub mod prelude;\nmod unit;\n{}",
                module_lines(&names)
            ),
        ),
        (
            "appa/src/prelude.rs".to_string(),
            names
                .iter()
                .map(|name| format!("pub use crate::{name}::*;\n"))
                .collect(),
        ),
        (
            "appa/src/unit.rs".to_string(),
            format!(
                "cfg_x! {{\n{uses}    use crate::prelude::S{};\n}}\n",
                width - 1
            ),
        ),
    ];
    for (index, name) in names.iter().enumerate() {
        files.push((
            format!("appa/src/{name}.rs"),
            format!("use crate::prelude::*;\npub struct S{index};\n"),
        ));
    }
    let changed = format!("appa/src/m{}.rs", width - 1);
    assert_selected_within_on_both_tasks(files, &changed, &["appa/src/unit.rs"], GLOB_SECONDS);
}
