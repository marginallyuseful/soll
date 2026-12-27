use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const VALUE: &str = "pub fn value() -> u32 {\n    1\n}\n";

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

fn committed(sources: &[(&str, &str)]) -> TempDir {
    let mut files = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            PACKAGE_MANIFEST.to_string(),
        ),
    ];
    for (path, content) in sources {
        files.push((format!("crates/fixture/src/{path}"), content.to_string()));
    }
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in &files {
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

fn selection(root: &Path, task: &[&str], changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .arg("--no-cache")
        .args(task)
        .args(["--changed", changed])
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

fn assert_selects(sources: &[(&str, &str)], task: &[&str], changed: &str, caller: &str) {
    let repo = committed(sources);
    let selected = selection(repo.path(), task, &format!("crates/fixture/src/{changed}"));
    let caller = format!("crates/fixture/src/{caller}");
    assert!(
        selected.contains(&caller),
        "a change of {changed} must select {caller}, got {selected:?}"
    );
}

const TEST_TASK: &[&str] = &["--task", "test"];
const DEFAULT_TASK: &[&str] = &[];

const USE_VALUE: &str =
    "use crate::wrapper::inner::value;\n\npub fn get() -> u32 {\n    value()\n}\n";
const WRAPPER_LIB: &str =
    "mod wrapper {\n    #[path = \"other.rs\"]\n    pub mod inner;\n}\npub mod caller;\n";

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

fn position(edges: &[(String, String, String)], target: &str) -> usize {
    edges
        .iter()
        .position(|edge| edge.0 == format!("crates/fixture/src/{target}"))
        .unwrap_or_else(|| panic!("no edge to {target}: {edges:?}"))
}

fn use_in_wrapper_module(task: &[&str], caller: &str) {
    assert_selects(
        &[
            ("lib.rs", WRAPPER_LIB),
            ("wrapper/other.rs", VALUE),
            ("caller.rs", caller),
        ],
        task,
        "wrapper/other.rs",
        "caller.rs",
    );
}

#[test]
fn use_in_wrapper_module_default_task() {
    use_in_wrapper_module(DEFAULT_TASK, USE_VALUE);
}

#[test]
fn use_in_wrapper_module_test_task() {
    use_in_wrapper_module(TEST_TASK, USE_VALUE);
}

#[test]
fn grouped_use_in_wrapper_module_selects_the_caller() {
    use_in_wrapper_module(
        DEFAULT_TASK,
        "use crate::wrapper::inner::{value, value as other};\n\npub fn get() -> u32 {\n    value() + other()\n}\n",
    );
}

#[test]
fn glob_use_in_wrapper_module_selects_the_caller() {
    use_in_wrapper_module(
        DEFAULT_TASK,
        "use crate::wrapper::inner::*;\n\npub fn get() -> u32 {\n    value()\n}\n",
    );
}

#[test]
fn module_use_in_wrapper_module_selects_the_caller() {
    use_in_wrapper_module(
        DEFAULT_TASK,
        "use crate::wrapper::inner;\n\npub fn get() -> u32 {\n    inner::value()\n}\n",
    );
}

fn use_through_path_on_inline_module(task: &[&str]) {
    assert_selects(
        &[
            (
                "lib.rs",
                "#[path = \"custom\"]\npub mod inline {\n    pub mod leaf;\n}\npub mod caller;\n",
            ),
            ("custom/leaf.rs", VALUE),
            (
                "caller.rs",
                "use crate::inline::leaf::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
            ),
        ],
        task,
        "custom/leaf.rs",
        "caller.rs",
    );
}

fn qualified_path_through_path_on_inline_module(task: &[&str]) {
    assert_selects(
        &[
            ("lib.rs", "pub mod outer;\npub mod caller;\n"),
            (
                "outer.rs",
                "#[path = \"custom2\"]\npub mod inline2 {\n    pub mod leaf2;\n}\n",
            ),
            ("custom2/leaf2.rs", VALUE),
            (
                "caller.rs",
                "pub fn get() -> u32 {\n    crate::outer::inline2::leaf2::value()\n}\n",
            ),
        ],
        task,
        "custom2/leaf2.rs",
        "caller.rs",
    );
}

fn qualified_path_with_orphan_file_at_default_place(task: &[&str]) {
    assert_selects(
        &[
            ("lib.rs", "pub mod c;\npub mod caller;\n"),
            ("c.rs", "#[path = \"c_real.rs\"]\npub mod d;\n"),
            ("c/d.rs", "pub fn value() -> u32 {\n    0\n}\n"),
            ("c_real.rs", VALUE),
            (
                "caller.rs",
                "pub fn get() -> u32 {\n    crate::c::d::value()\n}\n",
            ),
        ],
        task,
        "c_real.rs",
        "caller.rs",
    );
}

fn use_with_orphan_file_at_default_place(task: &[&str]) {
    assert_selects(
        &[
            ("lib.rs", "pub mod c;\npub mod caller;\n"),
            ("c.rs", "#[path = \"c_real.rs\"]\npub mod d;\n"),
            ("c/d.rs", "pub fn value() -> u32 {\n    0\n}\n"),
            ("c_real.rs", VALUE),
            (
                "caller.rs",
                "use crate::c::d::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
            ),
        ],
        task,
        "c_real.rs",
        "caller.rs",
    );
}

fn use_through_ancestor_with_path_on_inline_module(task: &[&str]) {
    assert_selects(
        &[
            ("lib.rs", "pub mod e;\npub mod caller;\n"),
            (
                "e.rs",
                "#[path = \"e_dir\"]\npub mod inl {\n    pub mod leaf;\n}\n",
            ),
            ("e_dir/leaf.rs", VALUE),
            (
                "caller.rs",
                "use crate::e::inl::leaf::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
            ),
        ],
        task,
        "e_dir/leaf.rs",
        "caller.rs",
    );
}

fn use_through_path_on_file_module(task: &[&str]) {
    assert_selects(
        &[
            ("lib.rs", "pub mod a;\npub mod caller;\n"),
            ("a.rs", "#[path = \"a/real_b.rs\"]\npub mod b;\n"),
            ("a/real_b.rs", VALUE),
            (
                "caller.rs",
                "use crate::a::b::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
            ),
        ],
        task,
        "a/real_b.rs",
        "caller.rs",
    );
}

macro_rules! both_tasks {
    ($($name:ident => $body:ident;)*) => {
        $(
            mod $name {
                use super::*;

                #[test]
                fn default_task() {
                    $body(DEFAULT_TASK);
                }

                #[test]
                fn test_task() {
                    $body(TEST_TASK);
                }
            }
        )*
    };
}

both_tasks! {
    use_through_path_on_inline_module_case => use_through_path_on_inline_module;
    qualified_path_through_path_on_inline_module_case => qualified_path_through_path_on_inline_module;
    qualified_path_with_orphan_file_case => qualified_path_with_orphan_file_at_default_place;
    use_with_orphan_file_case => use_with_orphan_file_at_default_place;
    use_through_ancestor_with_path_on_inline_module_case => use_through_ancestor_with_path_on_inline_module;
    control_use_through_path_on_file_module_case => use_through_path_on_file_module;
}

#[test]
fn orphan_file_edge_of_main_stays_first_and_the_path_target_is_added() {
    let repo = committed(&[
        ("lib.rs", "pub mod c;\npub mod caller;\n"),
        ("c.rs", "#[path = \"c_real.rs\"]\npub mod d;\n"),
        ("c/d.rs", "pub fn value() -> u32 {\n    0\n}\n"),
        ("c_real.rs", VALUE),
        (
            "caller.rs",
            "use crate::c::d::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
        ),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert!(
        position(&edges, "c/d.rs") < position(&edges, "c_real.rs"),
        "{edges:?}"
    );
    let literal = &edges[position(&edges, "c/d.rs")];
    assert_eq!(
        (literal.1.as_str(), literal.2.as_str()),
        ("Resolved", "c::d::value")
    );
}

#[test]
fn use_that_main_resolves_through_the_declaration_keeps_its_edge() {
    let repo = committed(&[
        (
            "lib.rs",
            "pub mod inner;\n#[path = \"other.rs\"]\npub mod moved;\npub mod caller;\n",
        ),
        ("inner.rs", VALUE),
        ("other.rs", VALUE),
        (
            "caller.rs",
            "use crate::inner::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
        ),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert_eq!(
        edges,
        vec![(
            "crates/fixture/src/inner.rs".to_string(),
            "Resolved".to_string(),
            "inner::value".to_string()
        )]
    );
}

#[test]
fn use_that_main_resolves_in_a_nested_module_keeps_its_edge() {
    let repo = committed(&[
        (
            "lib.rs",
            "pub mod outer;\n#[path = \"custom\"]\npub mod inline {\n    pub mod leaf;\n}\npub mod caller;\n",
        ),
        ("outer.rs", "pub mod inner;\n"),
        ("outer/inner.rs", VALUE),
        ("custom/leaf.rs", VALUE),
        (
            "caller.rs",
            "use crate::outer::inner::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
        ),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert_eq!(
        edges,
        vec![(
            "crates/fixture/src/outer/inner.rs".to_string(),
            "Resolved".to_string(),
            "outer::inner::value".to_string()
        )]
    );
}
