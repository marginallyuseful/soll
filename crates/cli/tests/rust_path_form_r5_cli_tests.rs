use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n";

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

fn committed(files: &[(String, String)]) -> TempDir {
    committed_with(files, PACKAGE_MANIFEST)
}

fn committed_with(files: &[(String, String)], manifest: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let mut all = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            manifest.to_string(),
        ),
    ];
    for (path, content) in files {
        all.push((format!("crates/fixture/{path}"), content.clone()));
    }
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

fn owned(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect()
}

fn selection_within(
    root: &Path,
    task: &[&str],
    changed: &str,
    limit: Duration,
) -> Option<BTreeSet<String>> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .arg("--no-cache")
        .args(task)
        .args(["--changed", changed])
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn soll binary");
    let start = Instant::now();
    let finished = loop {
        if child.try_wait().expect("poll soll binary").is_some() {
            break true;
        }
        if start.elapsed() > limit {
            child.kill().expect("kill soll binary");
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let output = child.wait_with_output().expect("collect soll output");
    if !finished {
        return None;
    }
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("soll output is JSON");
    Some(
        envelope["data"]["files"]
            .as_array()
            .expect("files must be an array")
            .iter()
            .map(|file| file["path"].as_str().expect("path is a string").to_string())
            .collect(),
    )
}

fn selection(root: &Path, task: &[&str], changed: &str) -> BTreeSet<String> {
    selection_within(
        root,
        task,
        &format!("crates/fixture/{changed}"),
        Duration::from_secs(120),
    )
    .expect("soll finished")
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

fn full(path: &str) -> String {
    format!("crates/fixture/{path}")
}

const USER: &str =
    "use crate::sys::fs::f;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n";
const FN_F: &str = "pub fn f() {}\n";

fn shadow_lib(unix_file: &str) -> String {
    format!(
        "#[cfg(unix)]\n#[path = \"{unix_file}\"]\nmod sys;\n#[cfg(windows)]\n#[path = \"windows\"]\nmod sys {{\n    pub mod fs;\n}}\nmod u;\n"
    )
}

fn sys_case() -> Vec<(String, String)> {
    owned(&[
        ("src/lib.rs", &shadow_lib("unix.rs")),
        ("src/unix.rs", "pub mod fs;\n"),
        ("src/fs.rs", FN_F),
        ("src/windows/fs.rs", FN_F),
        ("src/u.rs", USER),
    ])
}

fn imp_case() -> Vec<(String, String)> {
    owned(&[
        ("src/lib.rs", &shadow_lib("imp/unix.rs")),
        ("src/imp/unix.rs", "pub mod fs;\n"),
        ("src/imp/fs.rs", FN_F),
        ("src/windows/fs.rs", FN_F),
        ("src/u.rs", USER),
    ])
}

fn nested_case() -> Vec<(String, String)> {
    owned(&[
        ("src/lib.rs", &shadow_lib("unix.rs")),
        ("src/unix.rs", "pub mod fs;\n"),
        ("src/fs.rs", "pub mod g;\npub fn f() {}\n"),
        ("src/fs/g.rs", "pub fn g() {}\n"),
        ("src/windows/fs.rs", "pub fn g() {}\npub fn f() {}\n"),
        (
            "src/u.rs",
            "use crate::sys::fs::g;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n",
        ),
    ])
}

fn control_case() -> Vec<(String, String)> {
    owned(&[
        (
            "src/lib.rs",
            "#[cfg(unix)]\n#[path = \"unix.rs\"]\nmod sys;\n#[cfg(windows)]\nmod sys {\n    pub mod fs;\n}\nmod u;\n",
        ),
        ("src/unix.rs", "pub mod fs;\n"),
        ("src/fs.rs", FN_F),
        ("src/sys/fs.rs", FN_F),
        ("src/u.rs", USER),
    ])
}

fn selects_all(files: &[(String, String)], task: &[&str], changed: &[&str]) {
    let repo = committed(files);
    for file in changed {
        let selected = selection(repo.path(), task, file);
        assert!(
            selected.contains(&full("src/u.rs")),
            "a change of {file} must select src/u.rs, got {selected:?}"
        );
    }
}

#[test]
fn unix_and_windows_sys_select_the_user_default_task() {
    selects_all(
        &sys_case(),
        DEFAULT_TASK,
        &["src/fs.rs", "src/unix.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn unix_and_windows_sys_select_the_user_test_task() {
    selects_all(
        &sys_case(),
        TEST_TASK,
        &["src/fs.rs", "src/unix.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn imp_directory_file_selects_the_user_default_task() {
    selects_all(
        &imp_case(),
        DEFAULT_TASK,
        &["src/imp/fs.rs", "src/imp/unix.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn imp_directory_file_selects_the_user_test_task() {
    selects_all(
        &imp_case(),
        TEST_TASK,
        &["src/imp/fs.rs", "src/imp/unix.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn nested_file_below_the_unix_module_selects_the_user_default_task() {
    selects_all(
        &nested_case(),
        DEFAULT_TASK,
        &["src/fs/g.rs", "src/fs.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn nested_file_below_the_unix_module_selects_the_user_test_task() {
    selects_all(
        &nested_case(),
        TEST_TASK,
        &["src/fs/g.rs", "src/fs.rs", "src/windows/fs.rs"],
    );
}

#[test]
fn control_without_the_path_on_the_inline_module_selects_the_user_default_task() {
    selects_all(&control_case(), DEFAULT_TASK, &["src/sys/fs.rs"]);
}

#[test]
fn control_without_the_path_on_the_inline_module_selects_the_user_test_task() {
    selects_all(&control_case(), TEST_TASK, &["src/sys/fs.rs"]);
}

#[test]
fn unix_and_windows_sys_keep_the_edge_of_main_and_add_the_inline_edge() {
    let repo = committed(&sys_case());
    let edges = edges_of(repo.path(), "crates/fixture/src/u.rs");
    for target in ["src/fs.rs", "src/windows/fs.rs"] {
        assert!(
            edges
                .iter()
                .any(|edge| edge.0 == full(target) && edge.1 == "Resolved"),
            "missing edge to {target}: {edges:?}"
        );
    }
}
