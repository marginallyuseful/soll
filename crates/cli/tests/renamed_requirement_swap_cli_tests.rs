use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const TEST_MODULE: &str = "#[cfg(test)]\nmod t {\n    #[test]\n    fn t() {}\n}\n";

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed");
}

fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("a directory");
    std::fs::write(full, text).expect("a file");
}

fn member(name: &str, body: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{body}")
}

fn lock(z_depends_on_w: bool) -> String {
    let z = if z_depends_on_w {
        "dependencies = [\"w\"]\n"
    } else {
        ""
    };
    let mut text = String::from("version = 3\n");
    let both = "dependencies = [\"syn 1.0.0\", \"syn 2.0.0\"]\n";
    for (name, deps) in [
        ("a", both),
        ("c", "dependencies = [\"syn 2.0.0\"]\n"),
        ("d", "dependencies = [\"syn 1.0.0\"]\n"),
        ("w", ""),
        ("z", z),
    ] {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n{deps}"
        ));
    }
    for version in ["1.0.0", "2.0.0"] {
        text.push_str(&format!(
            "\n[[package]]\nname = \"syn\"\nversion = \"{version}\"\nsource = \"{REGISTRY}\"\nchecksum = \"s{version}\"\n"
        ));
    }
    text
}

fn declaration(version: &str, full: bool) -> String {
    let features = if full { ", features = [\"full\"]" } else { "" };
    format!("{{ package = \"syn\", version = \"{version}\"{features} }}")
}

fn renamed(first: (&str, bool), second: (&str, bool)) -> String {
    format!(
        "[dependencies]\ns1 = {}\ns2 = {}\n",
        declaration(first.0, first.1),
        declaration(second.0, second.1)
    )
}

struct Layout {
    root: String,
    a: String,
    a_build: bool,
    shared: bool,
}

fn layout(a: &str) -> Layout {
    Layout {
        root: "[workspace]\nmembers = [\"a\", \"c\", \"d\", \"w\", \"z\"]\nresolver = \"2\"\n"
            .to_string(),
        a: member("a", a),
        a_build: false,
        shared: false,
    }
}

fn write_layout(root: &Path, layout: &Layout, z_depends_on_w: bool) {
    write(root, "Cargo.toml", &layout.root);
    write(root, "a/Cargo.toml", &layout.a);
    write(root, "a/src/lib.rs", TEST_MODULE);
    if layout.a_build {
        write(root, "a/build.rs", "fn main() {}\n");
    }
    let _ = layout.shared;
    write(
        root,
        "c/Cargo.toml",
        &member("c", "[dependencies]\nsyn = \"2\"\n"),
    );
    write(root, "c/src/lib.rs", TEST_MODULE);
    write(
        root,
        "d/Cargo.toml",
        &member("d", "[dependencies]\nsyn = \"1\"\n"),
    );
    write(
        root,
        "d/src/lib.rs",
        &format!("pub fn u(_: syn::ItemFn) {{}}\n{TEST_MODULE}"),
    );
    write(root, "w/Cargo.toml", &member("w", ""));
    write(root, "w/src/lib.rs", TEST_MODULE);
    let z_body = if z_depends_on_w {
        "[dependencies]\nw = { path = \"../w\" }\n"
    } else {
        ""
    };
    write(root, "z/Cargo.toml", &member("z", z_body));
    write(root, "z/src/lib.rs", TEST_MODULE);
    write(root, "Cargo.lock", &lock(z_depends_on_w));
}

fn selected(root: &Path, task: Option<&str>) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
        .args(["--base", "HEAD~1", "--no-cache"])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("not JSON: {error}\nstdout: {stdout}"));
    json["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn run_case(base: &Layout, base_z: bool, head: &Layout, head_z: bool, expect_d: bool, label: &str) {
    let repository: TempDir = tempfile::tempdir().expect("a temporary directory");
    let root = repository.path();
    git(root, &["init", "-q"]);
    write_layout(root, base, base_z);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    write_layout(root, head, head_z);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change"]);
    for task in [Some("test"), None] {
        let files = selected(root, task);
        assert_eq!(
            files.contains("d/src/lib.rs"),
            expect_d,
            "{label} task={task:?}: {files:?}"
        );
    }
}

fn syn_layout(first: (&str, bool), second: (&str, bool)) -> Layout {
    layout(&renamed(first, second))
}

#[test]
fn control_dropping_the_feature_selects_the_reader() {
    let base = syn_layout(("1", true), ("2", false));
    let head = syn_layout(("1", false), ("2", false));
    run_case(&base, true, &head, true, true, "control");
}

#[test]
fn s2_swapping_two_renamed_versions_with_a_lock_change_selects_the_reader() {
    let base = syn_layout(("1", true), ("2", false));
    let head = syn_layout(("2", true), ("1", false));
    run_case(&base, true, &head, false, true, "S2");
}

#[test]
fn s3_swapping_one_key_between_two_tables_with_a_lock_change_selects_the_reader() {
    let before = "[dependencies]\nsyn = { version = \"1\", features = [\"full\"] }\n[build-dependencies]\nsyn = \"2\"\n";
    let after = "[dependencies]\nsyn = { version = \"2\", features = [\"full\"] }\n[build-dependencies]\nsyn = \"1\"\n";
    let mut base = layout(before);
    base.a_build = true;
    let mut head = layout(after);
    head.a_build = true;
    run_case(&base, true, &head, false, true, "S3");
}

#[test]
fn s4_swapping_workspace_dependencies_with_a_lock_change_selects_the_reader() {
    let inherit = "[dependencies]\ns1 = { workspace = true }\ns2 = { workspace = true }\n";
    let shared = |first: (&str, bool), second: (&str, bool)| {
        format!(
            "[workspace]\nmembers = [\"a\", \"c\", \"d\", \"w\", \"z\"]\nresolver = \"2\"\n[workspace.dependencies]\ns1 = {}\ns2 = {}\n",
            declaration(first.0, first.1),
            declaration(second.0, second.1)
        )
    };
    let mut base = layout(inherit);
    base.root = shared(("1", true), ("2", false));
    let mut head = layout(inherit);
    head.root = shared(("2", true), ("1", false));
    run_case(&base, true, &head, false, true, "S4");
}

#[test]
fn control_only_the_lock_changes_does_not_select_the_reader() {
    let same = syn_layout(("1", true), ("2", false));
    run_case(&same, true, &same, false, false, "control2");
}
