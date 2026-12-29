use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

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

const PKG: &str = "version = \"0.1.0\"\nedition = \"2021\"\n";

const CALL: &str = "#[test]\nfn t() {\n    zm::f();\n}\n";
const ARGUMENT: &str = "#[test]\nfn t() {\n    assert_eq!(zm::f(), ());\n}\n";
const BODY_USE: &str = "#[test]\nfn t() {\n    use zm::f;\n    f();\n}\n";
const TOP_USE: &str = "use zm::f;\n\n#[test]\nfn t() {\n    f();\n}\n";

enum Target {
    Lib,
    Bin,
}

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\n{PKG}{extra}")
}

fn shared_root_member(other: &str, target: Target, test: &str) -> Vec<(String, String)> {
    let section = match target {
        Target::Lib => "\n[lib]\npath = \"../zm/src/lib.rs\"\n",
        Target::Bin => "\n[[bin]]\nname = \"h\"\npath = \"../zm/src/lib.rs\"\n",
    };
    vec![
        (
            "Cargo.toml".to_owned(),
            format!("[workspace]\nresolver = \"2\"\nmembers = [\"zm\"]\nexclude = [\"{other}\"]\n"),
        ),
        ("zm/Cargo.toml".to_owned(), manifest("zm", "")),
        ("zm/src/lib.rs".to_owned(), "pub fn f() {}\n".to_owned()),
        ("zm/tests/t.rs".to_owned(), test.to_owned()),
        (format!("{other}/Cargo.toml"), manifest("aa", section)),
        (
            format!("{other}/tests/u.rs"),
            "#[test]\nfn u() {\n    aa::f();\n}\n".to_owned(),
        ),
    ]
}

fn shared_root_package(other: &str, test: &str) -> Vec<(String, String)> {
    vec![
        (
            "Cargo.toml".to_owned(),
            manifest("zm", &format!("\n[workspace]\nexclude = [\"{other}\"]\n")),
        ),
        ("src/lib.rs".to_owned(), "pub fn f() {}\n".to_owned()),
        ("tests/t.rs".to_owned(), test.to_owned()),
        (
            format!("{other}/Cargo.toml"),
            manifest("alt", "\n[lib]\npath = \"../src/lib.rs\"\n"),
        ),
        (
            format!("{other}/tests/u.rs"),
            "#[test]\nfn u() {\n    alt::f();\n}\n".to_owned(),
        ),
    ]
}

fn assert_selected(files: &[(String, String)], changed: &str, expected: &str) {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    let repo = repo_of(&borrowed);
    let mut missing = Vec::new();
    for args in [
        vec!["affected", "--changed", changed],
        vec!["affected", "--task", "test", "--changed", changed],
    ] {
        if !selection_of(repo.path(), &args).contains(expected) {
            missing.push(args.join(" "));
        }
    }
    assert!(
        missing.is_empty(),
        "{expected} is not selected by: {missing:?}"
    );
}

macro_rules! shared_root_tests {
    ($($name:ident: $other:literal, $target:expr, $test:expr;)*) => {
        $(
            #[test]
            fn $name() {
                assert_selected(
                    &shared_root_member($other, $target, $test),
                    "zm/src/lib.rs",
                    "zm/tests/t.rs",
                );
            }
        )*
    };
}

shared_root_tests! {
    excluded_lib_before_member_keeps_the_call: "aa", Target::Lib, CALL;
    excluded_lib_after_member_keeps_the_call: "zz", Target::Lib, CALL;
    excluded_lib_before_member_keeps_the_macro_argument: "aa", Target::Lib, ARGUMENT;
    excluded_lib_after_member_keeps_the_macro_argument: "zz", Target::Lib, ARGUMENT;
    excluded_lib_before_member_keeps_the_use_in_a_body: "aa", Target::Lib, BODY_USE;
    excluded_lib_after_member_keeps_the_use_in_a_body: "zz", Target::Lib, BODY_USE;
    excluded_bin_before_member_keeps_the_call: "aa", Target::Bin, CALL;
    excluded_bin_after_member_keeps_the_call: "zz", Target::Bin, CALL;
    excluded_lib_before_member_keeps_the_top_level_use_of_main: "aa", Target::Lib, TOP_USE;
    excluded_lib_after_member_keeps_the_top_level_use_of_main: "zz", Target::Lib, TOP_USE;
}

#[test]
fn root_package_with_an_alternate_lib_keeps_the_call() {
    let files = shared_root_package("alt", CALL);
    assert_selected(&files, "src/lib.rs", "tests/t.rs");
}

#[test]
fn root_package_with_a_late_alternate_lib_keeps_the_call() {
    let files = shared_root_package("zzalt", CALL);
    assert_selected(&files, "src/lib.rs", "tests/t.rs");
}

#[test]
fn root_package_with_an_alternate_lib_keeps_the_use_in_a_body() {
    let files = shared_root_package("alt", BODY_USE);
    assert_selected(&files, "src/lib.rs", "tests/t.rs");
}

fn shared_module_files(other: &str) -> Vec<(String, String)> {
    vec![
        (
            "Cargo.toml".to_owned(),
            format!("[workspace]\nresolver = \"2\"\nmembers = [\"zm\"]\nexclude = [\"{other}\"]\n"),
        ),
        ("zm/Cargo.toml".to_owned(), manifest("zm", "")),
        (
            "zm/src/lib.rs".to_owned(),
            "pub mod real;\npub mod sub;\npub mod user;\n".to_owned(),
        ),
        ("zm/src/real.rs".to_owned(), "pub fn f() {}\n".to_owned()),
        (
            "zm/src/sub/mod.rs".to_owned(),
            "pub mod facade;\npub mod real;\n".to_owned(),
        ),
        (
            "zm/src/sub/lib.rs".to_owned(),
            "pub mod facade;\npub mod real;\n".to_owned(),
        ),
        ("zm/src/sub/real.rs".to_owned(), "pub fn f() {}\n".to_owned()),
        (
            "zm/src/sub/facade.rs".to_owned(),
            "pub use crate::real::f;\n".to_owned(),
        ),
        (
            "zm/src/user.rs".to_owned(),
            "#[cfg(test)]\nmod tests {\n    items! { #[test] fn t() { crate::sub::facade::f(); } }\n}\n"
                .to_owned(),
        ),
        (
            format!("{other}/Cargo.toml"),
            manifest("aa", "\n[lib]\npath = \"../zm/src/sub/lib.rs\"\n"),
        ),
        (
            format!("{other}/tests/u.rs"),
            "items! { #[test] fn u() { crate::facade::f(); } }\n".to_owned(),
        ),
    ]
}

fn edges_from(files: &[(String, String)], file: &str) -> BTreeSet<String> {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    let repo = repo_of(&borrowed);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", file, "--no-cache"])
        .current_dir(repo.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll output was not valid JSON: {error}\n{stdout}"));
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| edge["to"].as_str().expect("to is a string").to_owned())
        .collect()
}

#[test]
fn excluded_lib_before_member_keeps_the_reexport_of_the_member_in_an_item_macro() {
    let files = shared_module_files("aa");
    assert_selected(&files, "zm/src/real.rs", "zm/src/user.rs");
}

#[test]
fn excluded_lib_after_member_keeps_the_reexport_of_the_member_in_an_item_macro() {
    let files = shared_module_files("zz");
    assert_selected(&files, "zm/src/real.rs", "zm/src/user.rs");
}

#[test]
fn excluded_lib_before_member_keeps_the_edge_of_the_member_reexport() {
    let edges = edges_from(&shared_module_files("aa"), "zm/src/user.rs");
    assert!(edges.contains("zm/src/real.rs"), "edges: {edges:?}");
}

#[test]
fn excluded_lib_after_member_keeps_the_edge_of_the_member_reexport() {
    let edges = edges_from(&shared_module_files("zz"), "zm/src/user.rs");
    assert!(edges.contains("zm/src/real.rs"), "edges: {edges:?}");
}

fn lib_path_files() -> Vec<(String, String)> {
    vec![
        (
            "Cargo.toml".to_owned(),
            "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"other\"]\n".to_owned(),
        ),
        (
            "other/Cargo.toml".to_owned(),
            manifest("other", "\n[lib]\npath = \"src2/x.rs\"\n"),
        ),
        ("other/src2/x.rs".to_owned(), "pub fn f() {}\n".to_owned()),
        (
            "app/Cargo.toml".to_owned(),
            manifest("app", "\n[dependencies]\nother = { path = \"../other\" }\n"),
        ),
        ("app/src/lib.rs".to_owned(), String::new()),
        (
            "app/tests/f.rs".to_owned(),
            "use ::other::f;\n\n#[test]\nfn t() {\n    f();\n}\n".to_owned(),
        ),
        ("other::f".to_owned(), "text\n".to_owned()),
    ]
}

fn edge_triples(files: &[(String, String)], file: &str) -> Vec<(String, String, String)> {
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(p, c)| (p.as_str(), c.as_str()))
        .collect();
    let repo = repo_of(&borrowed);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", file, "--no-cache"])
        .current_dir(repo.path())
        .output()
        .expect("spawn soll binary");
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("inspect output is JSON");
    let text =
        |edge: &serde_json::Value, key: &str| edge[key].as_str().unwrap_or_default().to_owned();
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| {
            (
                text(edge, "to"),
                text(edge, "kind"),
                text(edge, "rawSpecifier"),
            )
        })
        .collect()
}

#[test]
fn lib_path_crate_keeps_the_edge_of_main_next_to_the_file_edge() {
    let edges = edge_triples(&lib_path_files(), "app/tests/f.rs");
    let unresolved = (
        "other::f".to_owned(),
        "Unresolved".to_owned(),
        "other::f".to_owned(),
    );
    assert!(
        edges.contains(&unresolved),
        "edge of main is gone: {edges:?}"
    );
    assert!(
        edges.iter().any(|edge| edge.0 == "other/src2/x.rs"),
        "file edge is missing: {edges:?}"
    );
}

#[test]
fn lib_path_crate_keeps_the_selection_of_main_for_the_specifier_path() {
    assert_selected(&lib_path_files(), "other::f", "app/tests/f.rs");
}

#[test]
fn lib_path_crate_selects_the_importer_of_the_entry_file() {
    assert_selected(&lib_path_files(), "other/src2/x.rs", "app/tests/f.rs");
}
