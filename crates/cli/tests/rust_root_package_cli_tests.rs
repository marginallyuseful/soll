use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const MANIFEST: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);

const LIBRARY: [(&str, &str); 4] = [
    MANIFEST,
    (
        "src/lib.rs",
        "mod dep;\n\npub fn run() -> u32 {\n    dep::value()\n}\n",
    ),
    ("src/dep.rs", "pub fn value() -> u32 {\n    1\n}\n"),
    (
        "tests/it.rs",
        "use rootpkg::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 1);\n}\n",
    ),
];

const BINARY: [(&str, &str); 4] = [
    MANIFEST,
    (
        "src/main.rs",
        "mod dep;\n\nfn main() {\n    println!(\"{}\", dep::value());\n}\n",
    ),
    ("src/dep.rs", "pub fn value() -> u32 {\n    1\n}\n"),
    ("src/unrelated.rs", "pub fn other() {}\n"),
];

const BIN_DIRECTORY: [(&str, &str); 3] = [
    MANIFEST,
    (
        "src/bin/tool/main.rs",
        "mod helper;\n\nfn main() {\n    helper::help();\n}\n",
    ),
    ("src/bin/tool/helper.rs", "pub fn help() {}\n"),
];

const NESTED_MODULES: [(&str, &str); 7] = [
    MANIFEST,
    (
        "src/lib.rs",
        "mod foo;\nmod baz;\n\npub fn run() -> u32 {\n    foo::value() + baz::value()\n}\n",
    ),
    (
        "src/foo.rs",
        "mod bar;\n\npub fn value() -> u32 {\n    bar::value()\n}\n",
    ),
    ("src/foo/bar.rs", "pub fn value() -> u32 {\n    1\n}\n"),
    (
        "src/baz/mod.rs",
        "mod qux;\n\npub fn value() -> u32 {\n    qux::value()\n}\n",
    ),
    ("src/baz/qux.rs", "pub fn value() -> u32 {\n    2\n}\n"),
    (
        "tests/it.rs",
        "use rootpkg::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 3);\n}\n",
    ),
];

const INTEGRATION_TEST_MODULES: [(&str, &str); 6] = [
    MANIFEST,
    ("src/lib.rs", "pub fn run() {}\n"),
    (
        "tests/it.rs",
        "mod common;\n\n#[test]\nfn runs() {\n    common::setup();\n}\n",
    ),
    ("tests/common/mod.rs", "pub fn setup() {}\n"),
    (
        "tests/other.rs",
        "mod support;\n\n#[test]\nfn runs() {\n    support::setup();\n}\n",
    ),
    ("tests/support.rs", "pub fn setup() {}\n"),
];

const PATH_ATTRIBUTE: [(&str, &str); 4] = [
    MANIFEST,
    (
        "src/lib.rs",
        "#[path = \"custom.rs\"]\nmod types;\n\npub fn run() -> types::Thing {\n    types::Thing\n}\n",
    ),
    ("src/custom.rs", "pub struct Thing;\n"),
    (
        "tests/it.rs",
        "use rootpkg::run;\n\n#[test]\nfn runs() {\n    let _ = run();\n}\n",
    ),
];

const BUILD_SCRIPT: [(&str, &str); 4] = [
    MANIFEST,
    ("src/lib.rs", "pub fn run() {}\n"),
    (
        "build.rs",
        "mod build_support;\n\nfn main() {\n    build_support::prepare();\n}\n",
    ),
    ("build_support.rs", "pub fn prepare() {}\n"),
];

const BENCH_AND_EXAMPLE: [(&str, &str); 6] = [
    MANIFEST,
    ("src/lib.rs", "pub fn run() {}\n"),
    (
        "benches/speed/main.rs",
        "mod support;\n\nfn main() {\n    support::prepare();\n}\n",
    ),
    ("benches/speed/support.rs", "pub fn prepare() {}\n"),
    (
        "examples/demo/main.rs",
        "mod helper;\n\nfn main() {\n    helper::help();\n}\n",
    ),
    ("examples/demo/helper.rs", "pub fn help() {}\n"),
];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn committed_package(files: &[(&str, &str)]) -> TempDir {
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

fn soll(root: &Path, args: &[&str]) -> serde_json::Value {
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
    soll(root, &["affected", "--changed", changed])["data"]["files"]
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

fn module_edges(root: &Path, from: &str) -> Vec<(String, String)> {
    soll(root, &["inspect", from])["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == from)
        .map(|edge| {
            (
                edge["to"].as_str().unwrap_or_default().to_string(),
                edge["kind"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn paths(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|path| path.to_string()).collect()
}

fn assert_resolves(root: &Path, from: &str, to: &str) {
    let edges = module_edges(root, from);
    assert!(
        edges
            .iter()
            .any(|(target, kind)| target == to && kind != "Unresolved"),
        "{from} must resolve an edge to {to}, got {edges:?}"
    );
}

#[test]
fn rust_root_package_mod_in_lib_resolves_to_the_module_file() {
    let repo = committed_package(&LIBRARY);

    assert_resolves(repo.path(), "src/lib.rs", "src/dep.rs");
}

#[test]
fn rust_root_package_change_of_a_lib_module_selects_the_lib_and_the_integration_test() {
    let repo = committed_package(&LIBRARY);

    let selected = selection(repo.path(), "src/dep.rs");

    assert_eq!(
        selected,
        paths(&["src/dep.rs", "src/lib.rs", "tests/it.rs"])
    );
}

#[test]
fn rust_root_package_mod_in_main_resolves_to_the_module_file() {
    let repo = committed_package(&BINARY);

    assert_resolves(repo.path(), "src/main.rs", "src/dep.rs");
}

#[test]
fn rust_root_package_change_of_a_main_module_selects_main_and_not_an_unrelated_file() {
    let repo = committed_package(&BINARY);

    let selected = selection(repo.path(), "src/dep.rs");

    assert_eq!(selected, paths(&["src/dep.rs", "src/main.rs"]));
}

#[test]
fn rust_root_package_change_of_a_module_of_a_src_bin_target_selects_the_target() {
    let repo = committed_package(&BIN_DIRECTORY);

    assert_resolves(
        repo.path(),
        "src/bin/tool/main.rs",
        "src/bin/tool/helper.rs",
    );
    assert_eq!(
        selection(repo.path(), "src/bin/tool/helper.rs"),
        paths(&["src/bin/tool/helper.rs", "src/bin/tool/main.rs"])
    );
}

#[test]
fn rust_root_package_change_of_a_nested_module_file_selects_its_ancestors_and_the_test() {
    let repo = committed_package(&NESTED_MODULES);

    assert_resolves(repo.path(), "src/foo.rs", "src/foo/bar.rs");
    assert_eq!(
        selection(repo.path(), "src/foo/bar.rs"),
        paths(&["src/foo.rs", "src/foo/bar.rs", "src/lib.rs", "tests/it.rs"])
    );
}

#[test]
fn rust_root_package_change_of_a_module_below_a_mod_rs_file_selects_its_ancestors_and_the_test() {
    let repo = committed_package(&NESTED_MODULES);

    assert_resolves(repo.path(), "src/baz/mod.rs", "src/baz/qux.rs");
    assert_eq!(
        selection(repo.path(), "src/baz/qux.rs"),
        paths(&[
            "src/baz/mod.rs",
            "src/baz/qux.rs",
            "src/lib.rs",
            "tests/it.rs"
        ])
    );
}

#[test]
fn rust_root_package_integration_test_mod_resolves_to_a_mod_rs_file_and_to_a_sibling_file() {
    let repo = committed_package(&INTEGRATION_TEST_MODULES);

    assert_resolves(repo.path(), "tests/it.rs", "tests/common/mod.rs");
    assert_resolves(repo.path(), "tests/other.rs", "tests/support.rs");
    assert_eq!(
        selection(repo.path(), "tests/common/mod.rs"),
        paths(&["tests/common/mod.rs", "tests/it.rs"])
    );
    assert_eq!(
        selection(repo.path(), "tests/support.rs"),
        paths(&["tests/other.rs", "tests/support.rs"])
    );
}

#[test]
fn rust_root_package_path_attribute_keeps_the_edge_to_the_named_file() {
    let repo = committed_package(&PATH_ATTRIBUTE);

    assert_resolves(repo.path(), "src/lib.rs", "src/custom.rs");
    assert_eq!(
        selection(repo.path(), "src/custom.rs"),
        paths(&["src/custom.rs", "src/lib.rs", "tests/it.rs"])
    );
}

#[test]
fn rust_root_package_build_script_mod_resolves_to_a_file_at_the_package_root() {
    let repo = committed_package(&BUILD_SCRIPT);

    assert_resolves(repo.path(), "build.rs", "build_support.rs");
    assert_eq!(
        selection(repo.path(), "build_support.rs"),
        paths(&["build.rs", "build_support.rs"])
    );
}

#[test]
fn rust_root_package_bench_and_example_mods_resolve_from_the_target_directory() {
    let repo = committed_package(&BENCH_AND_EXAMPLE);

    assert_resolves(
        repo.path(),
        "benches/speed/main.rs",
        "benches/speed/support.rs",
    );
    assert_resolves(
        repo.path(),
        "examples/demo/main.rs",
        "examples/demo/helper.rs",
    );
    assert_eq!(
        selection(repo.path(), "benches/speed/support.rs"),
        paths(&["benches/speed/main.rs", "benches/speed/support.rs"])
    );
    assert_eq!(
        selection(repo.path(), "examples/demo/helper.rs"),
        paths(&["examples/demo/helper.rs", "examples/demo/main.rs"])
    );
}
