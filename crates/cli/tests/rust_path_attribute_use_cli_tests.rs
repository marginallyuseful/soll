use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const THING_TEST: &str =
    "use fixture::Thing;\n\n#[test]\nfn thing_exists() {\n    let _ = Thing;\n}\n";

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

fn selection(root: &Path, changed: &str, task: Option<&str>) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--changed", changed]);
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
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

const ANSWER: &str = "pub fn answer() -> u32 {\n    42\n}\n";
const USE_CALLER: &str = "use crate::inner::answer;\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn answer_is_42() {\n        assert_eq!(answer(), 42);\n    }\n}\n";
const NESTED_USE_CALLER: &str = "use crate::outer::inner::answer;\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn answer_is_42() {\n        assert_eq!(answer(), 42);\n    }\n}\n";
const CALLER_PATH: &str = "crates/fixture/src/caller.rs";

fn edges_of(root: &Path, file: &str) -> Vec<(String, String, String)> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", "--no-cache", file])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("inspect output is JSON");
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| {
            (
                edge["to"].as_str().unwrap_or_default().to_string(),
                edge["kind"].as_str().unwrap_or_default().to_string(),
                edge["rawSpecifier"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )
        })
        .collect()
}

fn assert_selects_caller(repo: &TempDir, changed: &str) {
    let mut misses = Vec::new();
    for task in [None, Some("test")] {
        let selected = selection(repo.path(), changed, task);
        for needed in [CALLER_PATH, "crates/fixture/tests/thing_test.rs"] {
            if !selected.contains(needed) {
                misses.push(format!("task {task:?} lost {needed}: {selected:?}"));
            }
        }
    }
    assert!(misses.is_empty(), "{}", misses.join("\n"));
}

#[test]
fn rust_use_of_a_file_level_path_attribute_module_selects_the_caller() {
    let repo = crate_with(&[
        (
            "lib.rs",
            "pub struct Thing;\n#[path = \"other.rs\"]\npub mod inner;\nmod caller;\n",
        ),
        ("other.rs", ANSWER),
        ("caller.rs", USE_CALLER),
    ]);

    assert_selects_caller(&repo, "crates/fixture/src/other.rs");
}

#[test]
fn rust_use_of_an_inline_module_path_attribute_module_selects_the_caller() {
    let repo = crate_with(&[
        (
            "lib.rs",
            "pub struct Thing;\npub mod outer {\n    #[path = \"other.rs\"]\n    pub mod inner;\n}\nmod caller;\n",
        ),
        ("outer/other.rs", ANSWER),
        ("caller.rs", NESTED_USE_CALLER),
    ]);

    assert_selects_caller(&repo, "crates/fixture/src/outer/other.rs");
}

#[test]
fn rust_use_that_main_resolves_to_a_file_keeps_the_edge_of_main() {
    let repo = crate_with(&[
        ("lib.rs", "pub struct Thing;\npub mod inner;\nmod caller;\n"),
        ("inner.rs", ANSWER),
        ("caller.rs", USE_CALLER),
    ]);

    let edges = edges_of(repo.path(), CALLER_PATH);

    assert_eq!(
        edges,
        vec![(
            "crates/fixture/src/inner.rs".to_string(),
            "Resolved".to_string(),
            "inner::answer".to_string()
        )]
    );
    assert_selects_caller(&repo, "crates/fixture/src/inner.rs");
}

#[test]
fn rust_use_with_a_literal_file_and_a_path_attribute_keeps_the_literal_edge_first() {
    let repo = crate_with(&[
        (
            "lib.rs",
            "pub struct Thing;\n#[path = \"other.rs\"]\npub mod inner;\nmod caller;\n",
        ),
        ("other.rs", ANSWER),
        ("inner.rs", ANSWER),
        ("caller.rs", USE_CALLER),
    ]);

    let edges = edges_of(repo.path(), CALLER_PATH);

    assert_eq!(
        edges.first().map(|edge| edge.0.as_str()),
        Some("crates/fixture/src/inner.rs"),
        "edges: {edges:?}"
    );
    assert_selects_caller(&repo, "crates/fixture/src/inner.rs");
}
