use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const LIB: &str = "crates/top/src/lib.rs";
const A: &str = "crates/top/src/a.rs";
const INNER: &str = "crates/top/src/a/inner.rs";
const USER: &str = "crates/top/src/user.rs";
const UNRELATED: &str = "crates/top/src/unrelated.rs";
const IT: &str = "crates/top/tests/it.rs";

const LIB_TEXT: &str =
    "pub mod a;\npub mod unrelated;\npub mod user;\n\npub const ROOT: u32 = 3;\n";
const A_TEXT: &str = "pub mod inner;\n\npub struct Thing;\n\npub fn f() -> u32 {\n    1\n}\n";
const INNER_TEXT: &str = "pub fn g() -> u32 {\n    2\n}\n";
const UNRELATED_TEXT: &str = "pub fn u() -> u32 {\n    4\n}\n";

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let base: [(&str, &str); 7] = [
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
        ),
        (
            "crates/top/Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (LIB, LIB_TEXT),
        (A, A_TEXT),
        (INNER, INNER_TEXT),
        (UNRELATED, UNRELATED_TEXT),
        (USER, ""),
    ];
    for (path, content) in base.iter().chain(files.iter()) {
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

fn with_test(body: &str) -> String {
    format!("{body}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn check() {{}}\n}}\n")
}

fn assert_selected(files: &[(&str, &str)], changed: &str, expected: &str) {
    let repo = repository(files);
    let selected = selection(repo.path(), changed);
    assert!(
        selected.contains(expected),
        "a change of {changed} must select {expected}, got {selected:?}"
    );
}

fn assert_not_selected(files: &[(&str, &str)], changed: &str, unexpected: &str) {
    let repo = repository(files);
    let selected = selection(repo.path(), changed);
    assert!(
        !selected.contains(unexpected),
        "a change of {changed} must not select {unexpected}, got {selected:?}"
    );
}

#[test]
fn a_crate_path_to_an_item_selects_the_user_of_the_module() {
    let user = with_test("pub fn h() -> u32 {\n    crate::a::f()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_crate_path_into_a_submodule_selects_the_user_of_the_submodule() {
    let user = with_test("pub fn h() -> u32 {\n    crate::a::inner::g()\n}");
    assert_selected(&[(USER, &user)], INNER, USER);
}

#[test]
fn a_crate_path_in_a_type_position_selects_the_user() {
    let user = with_test("pub fn h() -> crate::a::Thing {\n    todo!()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_crate_path_inside_a_macro_selects_the_user() {
    let user = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn check() {\n        assert_eq!(crate::a::f(), 1);\n    }\n}\n";
    assert_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_crate_path_to_an_item_of_the_crate_root_selects_the_user() {
    let user = with_test("pub fn h() -> u32 {\n    crate::ROOT\n}");
    assert_selected(&[(USER, &user)], LIB, USER);
}

#[test]
fn a_top_level_use_of_an_item_by_crate_path_selects_the_user() {
    let user = with_test("use crate::a::inner::g;\n\npub fn h() -> u32 {\n    g()\n}");
    assert_selected(&[(USER, &user)], INNER, USER);
}

#[test]
fn a_crate_use_inside_a_function_selects_the_user() {
    let user = with_test("pub fn h() -> u32 {\n    use crate::a::f;\n    f()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_crate_use_inside_an_inline_module_selects_the_user() {
    let user = "#[cfg(test)]\nmod tests {\n    use crate::a::f;\n\n    #[test]\n    fn check() {\n        let _ = f();\n    }\n}\n";
    assert_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_path_to_the_own_crate_by_name_selects_the_integration_test() {
    let it = "#[test]\nfn calls() {\n    assert_eq!(top::a::f(), 1);\n}\n";
    assert_selected(&[(IT, it)], A, IT);
}

#[test]
fn a_super_use_inside_a_function_selects_the_user() {
    let user = with_test("pub fn h() -> u32 {\n    use super::a::f;\n    f()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_super_path_inside_a_function_selects_the_user() {
    let user = with_test("pub fn h() -> u32 {\n    super::a::f()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_double_super_use_inside_an_inline_module_selects_the_user() {
    let user = "#[cfg(test)]\nmod tests {\n    use super::super::a::f;\n\n    #[test]\n    fn check() {\n        let _ = f();\n    }\n}\n";
    assert_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_super_use_in_a_submodule_file_selects_the_user_of_the_parent_module() {
    let a = format!("{A_TEXT}\npub mod sub;\n");
    let sub = with_test("pub fn h() -> u32 {\n    use super::f;\n    f()\n}");
    let files = [(A, a.as_str()), ("crates/top/src/a/sub.rs", sub.as_str())];
    assert_selected(&files, A, "crates/top/src/a/sub.rs");
}

#[test]
fn a_top_level_use_of_super_selects_the_user() {
    let user = with_test("use super::a;\n\npub fn h() -> u32 {\n    a::f()\n}");
    assert_selected(&[(USER, &user)], A, USER);
}

#[test]
fn a_glob_use_of_super_in_a_test_module_does_not_select_the_test() {
    let user = "pub fn h() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn check() {\n        assert_eq!(h(), 1);\n    }\n}\n";
    assert_not_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_use_of_super_that_names_an_inline_module_does_not_select_the_test() {
    let user = "pub mod a {\n    pub fn f() -> u32 {\n        4\n    }\n}\n\n#[cfg(test)]\nmod tests {\n    use super::a::f;\n\n    #[test]\n    fn check() {\n        assert_eq!(f(), 4);\n    }\n}\n";
    assert_not_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_crate_path_does_not_select_the_user_on_a_change_of_an_unrelated_module() {
    let user = with_test("pub fn h() -> u32 {\n    crate::a::f()\n}");
    assert_not_selected(&[(USER, &user)], UNRELATED, USER);
}

#[test]
fn a_crate_path_into_a_submodule_does_not_select_the_user_on_a_change_of_a_sibling() {
    let user = with_test("pub fn h() -> u32 {\n    crate::a::inner::g()\n}");
    assert_not_selected(&[(USER, &user)], UNRELATED, USER);
}

#[test]
fn a_super_path_that_stays_in_the_file_selects_nothing_else() {
    let user = "pub fn a() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::a;\n\n    #[test]\n    fn check() {\n        let _ = super::a();\n        let _ = a();\n    }\n}\n";
    assert_not_selected(&[(USER, user)], A, USER);
}

#[test]
fn a_self_path_to_an_inline_module_selects_nothing_else() {
    let user = "mod a {\n    pub fn f() -> u32 {\n        1\n    }\n}\n\npub fn h() -> u32 {\n    self::a::f()\n}\n";
    assert_not_selected(&[(USER, user)], A, USER);
}
