use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const OTHER_LIB: &str = "other/src/lib.rs";
const CORE_LIB: &str = "corelib/src/lib.rs";
const TESTED: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

type Files = Vec<(String, Option<String>)>;

fn file(path: &str, content: &str) -> (String, Option<String>) {
    (path.to_string(), Some(content.to_string()))
}

fn gone(path: &str) -> (String, Option<String>) {
    (path.to_string(), None)
}

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn workspace(members: &str, extra: &str) -> String {
    format!("[workspace]\nmembers = {members}\nresolver = \"2\"\n{extra}")
}

fn lock(members: &[(&str, &[&str])], registry: &[&str]) -> String {
    let mut out = String::from("version = 4\n");
    for (name, dependencies) in members {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n"
        ));
        if !dependencies.is_empty() {
            let list: Vec<String> = dependencies.iter().map(|d| format!("\"{d}\"")).collect();
            out.push_str(&format!("dependencies = [{}]\n", list.join(", ")));
        }
    }
    for name in registry {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{name}\"\n"
        ));
    }
    out
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn apply(root: &Path, files: &Files) {
    for (path, content) in files {
        let full = root.join(path);
        match content {
            Some(content) => {
                std::fs::create_dir_all(full.parent().unwrap()).unwrap();
                std::fs::write(full, content).unwrap();
            }
            None => {
                let _ = std::fs::remove_file(full);
            }
        }
    }
}

fn selected(base: &Files, change: &Files, task: Option<&str>) -> BTreeSet<String> {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    apply(root, base);
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);
    apply(root, change);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change"]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    command.args(["--base", "HEAD~1", "--no-cache"]);
    let output = command
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect()
}

fn assert_selects(base: &Files, change: &Files, expected: &[&str]) {
    for task in [Some("test"), None] {
        let found = selected(base, change, task);
        for path in expected {
            assert!(
                found.contains(*path),
                "task {task:?}: {path} not in {found:?}"
            );
        }
    }
}

fn assert_selects_not(base: &Files, change: &Files, unexpected: &[&str]) {
    for task in [Some("test"), None] {
        let found = selected(base, change, task);
        for path in unexpected {
            assert!(!found.contains(*path), "task {task:?}: {path} in {found:?}");
        }
    }
}

fn path_lock(tool: Option<&[&str]>, extra: &[(&'static str, &[&str])]) -> String {
    let mut members: Vec<(&str, &[&str])> = vec![("other", &["x"]), ("x", &[])];
    if let Some(dependencies) = tool {
        members.push(("tool", dependencies));
    }
    members.extend(extra.iter().copied());
    lock(&members, &[])
}

fn tool_files(dependency: &str) -> Files {
    vec![
        file("tool/Cargo.toml", &package("tool", dependency)),
        file("tool/src/lib.rs", TESTED),
    ]
}

fn remove_tool() -> Files {
    vec![gone("tool/Cargo.toml"), gone("tool/src/lib.rs")]
}

fn excluded_path_base(members: &str, extra_files: Files) -> Files {
    let mut files = vec![
        file("Cargo.toml", &workspace(members, "exclude = [\"x\"]\n")),
        file("x/Cargo.toml", &package("x", "[features]\nf = []\n")),
        file("x/src/lib.rs", "#[cfg(feature = \"f\")]\npub fn f() {}\n"),
        file(
            "other/Cargo.toml",
            &package("other", "[dependencies]\nx = { path = \"../x\" }\n"),
        ),
        file(
            "other/src/lib.rs",
            &format!("pub fn u() {{ x::f() }}\n{TESTED}"),
        ),
    ];
    files.extend(tool_files(
        "[dependencies]\nx = { path = \"../x\", features = [\"f\"] }\n",
    ));
    files.extend(extra_files);
    files.push(file(
        "Cargo.lock",
        &path_lock(Some(&["x"]), &glob_extra(members)),
    ));
    files
}

fn glob_extra(members: &str) -> Vec<(&'static str, &'static [&'static str])> {
    if members.contains('*') {
        vec![("tz", &[])]
    } else {
        vec![]
    }
}

#[test]
fn a_deleted_member_takes_its_requested_feature_with_it() {
    let base = excluded_path_base("[\"other\", \"tool\"]", vec![]);
    let mut change = remove_tool();
    change.push(file(
        "Cargo.toml",
        &workspace("[\"other\"]", "exclude = [\"x\"]\n"),
    ));
    change.push(file("Cargo.lock", &path_lock(None, &[])));
    assert_selects(&base, &change, &[OTHER_LIB]);
}

#[test]
fn a_member_entry_dropped_with_the_files_kept_takes_its_feature_with_it() {
    let base = excluded_path_base("[\"other\", \"tool\"]", vec![]);
    let change = vec![
        file(
            "Cargo.toml",
            &workspace("[\"other\"]", "exclude = [\"x\"]\n"),
        ),
        file("Cargo.lock", &path_lock(None, &[])),
    ];
    assert_selects(&base, &change, &[OTHER_LIB]);
}

#[test]
fn a_deleted_folder_of_a_glob_member_takes_its_feature_with_it() {
    let base = excluded_path_base(
        "[\"other\", \"t*\"]",
        vec![
            file("tz/Cargo.toml", &package("tz", "")),
            file("tz/src/lib.rs", TESTED),
        ],
    );
    let mut change = remove_tool();
    change.push(file("Cargo.lock", &path_lock(None, &[("tz", &[])])));
    assert_selects(&base, &change, &[OTHER_LIB]);
}

fn core_base() -> Files {
    vec![
        file(
            "Cargo.toml",
            &workspace("[\"corelib\", \"other\", \"tool\"]", ""),
        ),
        file(
            "corelib/Cargo.toml",
            &package("corelib", "[features]\nf = []\n"),
        ),
        file(
            "corelib/src/lib.rs",
            &format!("#[cfg(feature = \"f\")]\npub fn f() {{}}\n{TESTED}"),
        ),
        file(
            "other/Cargo.toml",
            &package(
                "other",
                "[dependencies]\ncorelib = { path = \"../corelib\" }\n",
            ),
        ),
        file(
            "other/src/lib.rs",
            &format!("pub fn u() {{ corelib::f() }}\n{TESTED}"),
        ),
        file(
            "tool/Cargo.toml",
            &package(
                "tool",
                "[dependencies]\ncorelib = { path = \"../corelib\", features = [\"f\"] }\n",
            ),
        ),
        file("tool/src/lib.rs", TESTED),
        file(
            "Cargo.lock",
            &lock(
                &[
                    ("corelib", &[]),
                    ("other", &["corelib"]),
                    ("tool", &["corelib"]),
                ],
                &[],
            ),
        ),
    ]
}

#[test]
fn a_deleted_member_takes_a_feature_of_a_workspace_member_with_it() {
    let mut change = remove_tool();
    change.push(file(
        "Cargo.toml",
        &workspace("[\"corelib\", \"other\"]", ""),
    ));
    change.push(file(
        "Cargo.lock",
        &lock(&[("corelib", &[]), ("other", &["corelib"])], &[]),
    ));
    assert_selects(&core_base(), &change, &[OTHER_LIB, CORE_LIB]);
}

fn registry_base(tool_dependency: &str, other_dependency: &str) -> Files {
    vec![
        file("Cargo.toml", &workspace("[\"other\", \"tool\"]", "")),
        file(
            "other/Cargo.toml",
            &package("other", &format!("[dependencies]\n{other_dependency}\n")),
        ),
        file("other/src/lib.rs", TESTED),
        file("tool/Cargo.toml", &package("tool", tool_dependency)),
        file("tool/src/lib.rs", TESTED),
        file(
            "Cargo.lock",
            &lock(&[("other", &["x"]), ("tool", &["x"])], &["x"]),
        ),
    ]
}

fn remove_tool_from_registry_workspace() -> Files {
    vec![
        gone("tool/Cargo.toml"),
        gone("tool/src/lib.rs"),
        file("Cargo.toml", &workspace("[\"other\"]", "")),
        file("Cargo.lock", &lock(&[("other", &["x"])], &["x"])),
    ]
}

#[test]
fn a_deleted_member_takes_a_registry_request_with_it() {
    let features = "features = [\"f\"]";
    let cases = [
        (
            "normal",
            format!("[dependencies]\nx = {{ version = \"1\", {features} }}\n"),
            "x = \"1\"",
        ),
        (
            "dev",
            format!("[dev-dependencies]\nx = {{ version = \"1\", {features} }}\n"),
            "x = \"1\"",
        ),
        (
            "build",
            format!("[build-dependencies]\nx = {{ version = \"1\", {features} }}\n"),
            "x = \"1\"",
        ),
        (
            "target",
            format!("[target.'cfg(unix)'.dependencies]\nx = {{ version = \"1\", {features} }}\n"),
            "x = \"1\"",
        ),
        (
            "renamed",
            format!("[dependencies]\ny = {{ package = \"x\", version = \"1\", {features} }}\n"),
            "x = \"1\"",
        ),
        (
            "default features",
            "[dependencies]\nx = \"1\"\n".to_string(),
            "x = { version = \"1\", default-features = false }",
        ),
    ];
    for (label, tool, other) in cases {
        let base = registry_base(&tool, other);
        let found = selected(&base, &remove_tool_from_registry_workspace(), Some("test"));
        assert!(found.contains(OTHER_LIB), "{label}: {found:?}");
        let found = selected(&base, &remove_tool_from_registry_workspace(), None);
        assert!(found.contains(OTHER_LIB), "{label} default task: {found:?}");
    }
}

#[test]
fn an_added_member_adds_its_requested_feature() {
    let base = vec![
        file(
            "Cargo.toml",
            &workspace("[\"other\"]", "exclude = [\"x\"]\n"),
        ),
        file("x/Cargo.toml", &package("x", "[features]\nf = []\n")),
        file("x/src/lib.rs", "#[cfg(feature = \"f\")]\npub fn f() {}\n"),
        file(
            "other/Cargo.toml",
            &package("other", "[dependencies]\nx = { path = \"../x\" }\n"),
        ),
        file(
            "other/src/lib.rs",
            &format!("pub fn u() {{ x::f() }}\n{TESTED}"),
        ),
    ];
    let mut change = tool_files("[dependencies]\nx = { path = \"../x\", features = [\"f\"] }\n");
    change.push(file(
        "Cargo.toml",
        &workspace("[\"other\", \"tool\"]", "exclude = [\"x\"]\n"),
    ));
    assert_selects(&base, &change, &[OTHER_LIB]);
}

#[test]
fn an_added_entry_for_existing_files_adds_the_feature_of_that_member() {
    let mut base = excluded_path_base("[\"other\"]", vec![]);
    base[0] = file(
        "Cargo.toml",
        &workspace("[\"other\"]", "exclude = [\"x\"]\n"),
    );
    let last = base.len() - 1;
    base[last] = file("Cargo.lock", &path_lock(None, &[]));
    let change = vec![
        file(
            "Cargo.toml",
            &workspace("[\"other\", \"tool\"]", "exclude = [\"x\"]\n"),
        ),
        file("Cargo.lock", &path_lock(Some(&["x"]), &[])),
    ];
    assert_selects(&base, &change, &[OTHER_LIB]);
}

#[test]
fn control_a_member_that_stays_and_drops_the_feature_selects_the_user() {
    let base = excluded_path_base("[\"other\", \"tool\"]", vec![]);
    let mut change = tool_files("[dependencies]\nx = { path = \"../x\" }\n");
    change.push(file("Cargo.lock", &path_lock(Some(&["x"]), &[])));
    assert_selects(&base, &change, &[OTHER_LIB]);
}

#[test]
fn control_a_deleted_member_without_a_dependency_does_not_select_the_user() {
    let base = vec![
        file("Cargo.toml", &workspace("[\"other\", \"tool\"]", "")),
        file("other/Cargo.toml", &package("other", "")),
        file("other/src/lib.rs", TESTED),
        file("tool/Cargo.toml", &package("tool", "")),
        file("tool/src/lib.rs", TESTED),
        file("Cargo.lock", &lock(&[("other", &[]), ("tool", &[])], &[])),
    ];
    let change = vec![
        gone("tool/Cargo.toml"),
        gone("tool/src/lib.rs"),
        file("Cargo.toml", &workspace("[\"other\"]", "")),
        file("Cargo.lock", &lock(&[("other", &[])], &[])),
    ];
    assert_selects_not(&base, &change, &[OTHER_LIB]);
}
