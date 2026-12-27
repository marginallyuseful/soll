use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const VALUE: &str = "pub fn value() -> u32 {\n    1\n}\n";
const CALLER: &str = "use crate::inner::value;\n\npub fn get() -> u32 {\n    value()\n}\n";

const TEST_TASK: &[&str] = &["--task", "test"];
const DEFAULT_TASK: &[&str] = &[];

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

fn committed(files: &[(&str, &str)]) -> TempDir {
    let mut all = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            PACKAGE_MANIFEST.to_string(),
        ),
    ];
    for (path, content) in files {
        let path = format!("crates/fixture/{path}");
        all.retain(|(known, _)| *known != path);
        all.push((path, content.to_string()));
    }
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in &all {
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

fn assert_selects(files: &[(&str, &str)], task: &[&str], changed: &str, user: &str) {
    let repo = committed(files);
    let selected = selection(repo.path(), task, &format!("crates/fixture/{changed}"));
    let user = format!("crates/fixture/{user}");
    assert!(
        selected.contains(&user),
        "a change of {changed} must select {user}, got {selected:?}"
    );
}

const CFG_LIB: &str = "#[cfg(unix)]\n#[path = \"unix.rs\"]\npub mod sys;\n#[cfg(not(unix))]\n#[path = \"other.rs\"]\npub mod sys;\npub mod caller;\n";
const CFG_CALLER: &str = "use crate::sys::value;\n\npub fn get() -> u32 {\n    value()\n}\n";

fn cfg_variants(task: &[&str], changed: &str) {
    assert_selects(
        &[
            ("src/lib.rs", CFG_LIB),
            ("src/unix.rs", VALUE),
            ("src/other.rs", VALUE),
            ("src/caller.rs", CFG_CALLER),
        ],
        task,
        changed,
        "src/caller.rs",
    );
}

#[test]
fn cfg_variant_unix_file_selects_the_user_default_task() {
    cfg_variants(DEFAULT_TASK, "src/unix.rs");
}

#[test]
fn cfg_variant_unix_file_selects_the_user_test_task() {
    cfg_variants(TEST_TASK, "src/unix.rs");
}

#[test]
fn cfg_variant_other_file_selects_the_user_default_task() {
    cfg_variants(DEFAULT_TASK, "src/other.rs");
}

#[test]
fn cfg_variant_other_file_selects_the_user_test_task() {
    cfg_variants(TEST_TASK, "src/other.rs");
}

const CHILD_LIB: &str = "#[path = \"sub/other.rs\"]\npub mod inner;\npub mod caller;\n";
const CHILD_CALLER: &str = "use crate::inner::z::value;\n\npub fn get() -> u32 {\n    value()\n}\n";

fn child_of_path_file(task: &[&str], changed: &str) {
    assert_selects(
        &[
            ("src/lib.rs", CHILD_LIB),
            ("src/sub/other.rs", "pub mod z;\n"),
            ("src/sub/z.rs", VALUE),
            ("src/caller.rs", CHILD_CALLER),
        ],
        task,
        changed,
        "src/caller.rs",
    );
}

#[test]
fn child_of_path_file_selects_the_user_default_task() {
    child_of_path_file(DEFAULT_TASK, "src/sub/z.rs");
}

#[test]
fn child_of_path_file_selects_the_user_test_task() {
    child_of_path_file(TEST_TASK, "src/sub/z.rs");
}

#[test]
fn parent_path_file_selects_the_user_default_task() {
    child_of_path_file(DEFAULT_TASK, "src/sub/other.rs");
}

#[test]
fn parent_path_file_selects_the_user_test_task() {
    child_of_path_file(TEST_TASK, "src/sub/other.rs");
}

fn probe(files: &[(&str, &str)], changed: &str, user: &str) {
    for task in [DEFAULT_TASK, TEST_TASK] {
        assert_selects(files, task, changed, user);
    }
}

#[test]
#[ignore = "red on this head, not fixed here"]
fn probe_reexport_with_alias_at_the_crate_root() {
    probe(
        &[
            (
                "src/lib.rs",
                "pub mod inner;\npub use inner::value as ans;\npub mod caller;\n",
            ),
            ("src/inner.rs", VALUE),
            (
                "src/caller.rs",
                "use crate::ans;\n\npub fn get() -> u32 {\n    ans()\n}\n",
            ),
        ],
        "src/inner.rs",
        "src/caller.rs",
    );
}

#[test]
#[ignore = "red on this head, not fixed here"]
fn probe_library_path_outside_src() {
    probe(
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\npath = \"lib/root.rs\"\n",
            ),
            ("lib/root.rs", "pub mod inner;\npub mod caller;\n"),
            ("lib/inner.rs", VALUE),
            ("lib/caller.rs", CALLER),
        ],
        "lib/inner.rs",
        "lib/caller.rs",
    );
}

fn target_with_plain_mod(root: &str) {
    let dir = root.rsplit_once('/').map_or("", |(dir, _)| dir);
    let at = |name: &str| format!("{dir}/{name}");
    probe(
        &[
            (
                root,
                "mod inner;\nmod caller;\n\nfn main() {\n    println!(\"{}\", caller::get());\n}\n",
            ),
            (&at("inner.rs"), VALUE),
            (&at("caller.rs"), CALLER),
        ],
        &at("inner.rs"),
        &at("caller.rs"),
    );
}

#[test]
#[ignore = "red on this head, not fixed here"]
fn probe_bin_directory_target() {
    target_with_plain_mod("src/bin/x/main.rs");
}

#[test]
#[ignore = "red on this head, not fixed here"]
fn probe_example_directory_target() {
    target_with_plain_mod("examples/ex/main.rs");
}

#[test]
#[ignore = "red on this head, not fixed here"]
fn probe_integration_test_directory_target() {
    target_with_plain_mod("tests/it/main.rs");
}

#[test]
fn probe_control_plain_library_root() {
    probe(
        &[
            ("src/lib.rs", "pub mod inner;\npub mod caller;\n"),
            ("src/inner.rs", VALUE),
            ("src/caller.rs", CALLER),
        ],
        "src/inner.rs",
        "src/caller.rs",
    );
}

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

#[test]
fn cfg_variants_keep_the_literal_edge_first_and_add_the_other_variant() {
    let repo = committed(&[
        ("src/lib.rs", CFG_LIB),
        ("src/unix.rs", VALUE),
        ("src/other.rs", VALUE),
        ("src/caller.rs", CFG_CALLER),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert!(
        position(&edges, "unix.rs") < position(&edges, "other.rs"),
        "{edges:?}"
    );
    assert!(
        edges
            .iter()
            .any(|edge| edge.1 == "Unresolved" && edge.2 == "sys::value"),
        "the edge of main stays: {edges:?}"
    );
}

#[test]
fn child_of_path_file_keeps_the_edge_of_main_first() {
    let repo = committed(&[
        ("src/lib.rs", CHILD_LIB),
        ("src/sub/other.rs", "pub mod z;\n"),
        ("src/sub/z.rs", VALUE),
        ("src/caller.rs", CHILD_CALLER),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert!(
        position(&edges, "sub/z.rs") < position(&edges, "sub/other.rs"),
        "{edges:?}"
    );
}

#[test]
fn use_that_main_resolves_through_another_reducer_keeps_its_single_edge() {
    let repo = committed(&[
        (
            "src/lib.rs",
            "pub mod plain;\npub mod caller;\n#[path = \"sub/other.rs\"]\npub mod inner;\n",
        ),
        ("src/plain.rs", VALUE),
        ("src/sub/other.rs", VALUE),
        (
            "src/caller.rs",
            "use crate::plain::value;\n\npub fn get() -> u32 {\n    value()\n}\n",
        ),
    ]);
    let edges = edges_of(repo.path(), "crates/fixture/src/caller.rs");
    assert_eq!(
        edges,
        vec![(
            "crates/fixture/src/plain.rs".to_string(),
            "Resolved".to_string(),
            "plain::value".to_string()
        )]
    );
}
