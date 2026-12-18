use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const CRATE_FILES: [(&str, &str); 6] = [
    (
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
    ),
    (
        "crates/fixture/Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    (
        "crates/fixture/src/lib.rs",
        "pub mod types;\npub use types::*;\n",
    ),
    ("crates/fixture/src/types.rs", "pub struct Thing;\n"),
    ("crates/fixture/src/unrelated.rs", "pub struct Other;\n"),
    (
        "crates/fixture/tests/thing_test.rs",
        "use fixture::Thing;\n\n#[test]\nfn thing_exists() {\n    let _ = Thing;\n}\n",
    ),
];

const CRATE_AND_CHILD_MODULE_WITH_ONE_NAME: [(&str, &str); 7] = [
    (
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n",
    ),
    (
        "crates/fixture/Cargo.toml",
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("crates/fixture/src/lib.rs", "pub mod a;\npub mod x;\n"),
    ("crates/fixture/src/x.rs", "pub struct RootThing;\n"),
    (
        "crates/fixture/src/a.rs",
        "mod x;\nuse crate::x::*;\n\npub fn make() -> RootThing {\n    let _ = x::ChildThing;\n    RootThing\n}\n",
    ),
    ("crates/fixture/src/a/x.rs", "pub struct ChildThing;\n"),
    (
        "crates/fixture/tests/make_test.rs",
        "use fixture::a::make;\n\n#[test]\nfn makes() {\n    let _ = make();\n}\n",
    ),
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

fn committed_crate(files: &[(&str, &str)]) -> TempDir {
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

#[test]
fn rust_mod_reexport_change_of_the_module_file_selects_the_dependents() {
    let repo = committed_crate(&CRATE_FILES);

    let selected = selection(repo.path(), "crates/fixture/src/types.rs");

    let dependents: BTreeSet<String> = [
        "crates/fixture/src/lib.rs",
        "crates/fixture/src/types.rs",
        "crates/fixture/tests/thing_test.rs",
    ]
    .iter()
    .map(|path| path.to_string())
    .collect();
    assert_eq!(selected, dependents);
}

#[test]
fn rust_mod_reexport_use_of_a_crate_module_keeps_its_edge_when_a_child_module_has_the_name() {
    let repo = committed_crate(&CRATE_AND_CHILD_MODULE_WITH_ONE_NAME);

    let selected = selection(repo.path(), "crates/fixture/src/x.rs");

    assert!(selected.contains("crates/fixture/src/a.rs"), "{selected:?}");
}
