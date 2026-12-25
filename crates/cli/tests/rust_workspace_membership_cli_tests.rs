use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

type Files = Vec<(String, String)>;

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn file(path: &str, content: &str) -> (String, String) {
    (path.to_string(), content.to_string())
}

fn root_files(root_manifest: &str) -> Files {
    vec![
        file("Cargo.toml", root_manifest),
        file("src/lib.rs", "pub mod dep;\n"),
        file("src/dep.rs", "pub fn value() -> u32 {\n    1\n}\n"),
    ]
}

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

fn resolved_targets(root: &Path, from: &str) -> Vec<String> {
    soll(root, &["inspect", from])["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == from && edge["kind"] != "Unresolved")
        .map(|edge| edge["to"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn paths(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|path| path.to_string()).collect()
}

fn demo_below_root() -> Files {
    let mut files = root_files(&manifest("root", ""));
    files.push(file(
        "ex/demo/Cargo.toml",
        &manifest("demo", "\n[dependencies]\nroot = { path = \"../..\" }\n"),
    ));
    files.push(file("ex/demo/src/lib.rs", ""));
    files.push(file(
        "ex/demo/tests/t.rs",
        "use root::dep;\n\n#[test]\nfn runs() {\n    dep::value();\n}\n",
    ));
    files
}

#[test]
fn a_crate_path_of_an_excluded_package_does_not_resolve_to_a_root_file() {
    let mut files = root_files(&manifest(
        "root",
        "\n[workspace]\nexclude = [\"tools/t\"]\n",
    ));
    files.push(file("tools/t/Cargo.toml", &manifest("t", "")));
    files.push(file(
        "tools/t/src/lib.rs",
        "use crate::dep;\n\n#[test]\nfn works() {}\n",
    ));
    let repo = committed(&files);

    assert_eq!(
        resolved_targets(repo.path(), "tools/t/src/lib.rs"),
        Vec::<String>::new()
    );
    assert_eq!(
        selection(repo.path(), "src/dep.rs"),
        paths(&["src/dep.rs", "src/lib.rs"])
    );
}

#[test]
fn a_crate_path_of_a_standalone_package_below_a_member_does_not_resolve_to_the_member() {
    let mut files = vec![
        file(
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\"]\n",
        ),
        file("crates/alpha/Cargo.toml", &manifest("alpha", "")),
        file("crates/alpha/src/lib.rs", "pub mod inner;\n"),
        file("crates/alpha/src/inner.rs", "pub fn value() {}\n"),
    ];
    files.push(file(
        "crates/alpha/tools/s/Cargo.toml",
        &manifest("s", "\n[workspace]\n"),
    ));
    files.push(file(
        "crates/alpha/tools/s/src/lib.rs",
        "use crate::inner;\n\n#[test]\nfn works() {}\n",
    ));
    let repo = committed(&files);

    assert_eq!(
        resolved_targets(repo.path(), "crates/alpha/tools/s/src/lib.rs"),
        Vec::<String>::new()
    );
}

#[test]
fn a_standalone_package_below_the_root_keeps_its_edge_to_the_root_file() {
    let repo = committed(&demo_below_root());

    assert_eq!(
        resolved_targets(repo.path(), "ex/demo/tests/t.rs"),
        vec!["src/lib.rs".to_string()]
    );
}

#[test]
fn a_change_of_a_root_file_still_selects_the_file_of_the_standalone_package() {
    let repo = committed(&demo_below_root());

    assert_eq!(
        selection(repo.path(), "src/dep.rs"),
        paths(&["src/dep.rs", "src/lib.rs", "ex/demo/tests/t.rs"])
    );
}

const PATH_ONLY_LIB: &str = "pub fn g() {\n    crate::dep::f();\n}\n";
const DEP_FILE: &str = "pub fn f() {}\n";

fn path_only_crates(with_dep_file: bool) -> Files {
    let mut files = root_files(&manifest(
        "root",
        "\n[workspace]\nexclude = [\"tools/excl\"]\n",
    ));
    files.push(file("tools/excl/Cargo.toml", &manifest("excl", "")));
    files.push(file("tools/excl/src/lib.rs", PATH_ONLY_LIB));
    files.push(file(
        "ex/alone/Cargo.toml",
        &manifest("alone", "\n[workspace]\n"),
    ));
    files.push(file("ex/alone/src/lib.rs", PATH_ONLY_LIB));
    if with_dep_file {
        files.push(file("tools/excl/src/dep.rs", DEP_FILE));
        files.push(file("ex/alone/src/dep.rs", DEP_FILE));
    }
    files
}

#[test]
fn a_path_without_use_of_a_standalone_or_excluded_package_does_not_get_an_edge_to_the_root_file() {
    let repo = committed(&path_only_crates(false));

    assert_eq!(
        resolved_targets(repo.path(), "tools/excl/src/lib.rs"),
        Vec::<String>::new()
    );
    assert_eq!(
        resolved_targets(repo.path(), "ex/alone/src/lib.rs"),
        Vec::<String>::new()
    );
}

#[test]
fn a_path_without_use_of_a_standalone_or_excluded_package_gets_an_edge_to_its_own_file() {
    let repo = committed(&path_only_crates(true));

    assert_eq!(
        resolved_targets(repo.path(), "tools/excl/src/lib.rs"),
        vec!["tools/excl/src/dep.rs".to_string()]
    );
    assert_eq!(
        resolved_targets(repo.path(), "ex/alone/src/lib.rs"),
        vec!["ex/alone/src/dep.rs".to_string()]
    );
}
