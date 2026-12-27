use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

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

const FN_F: &str = "pub fn f() {}\n";
const USER_WITH_TEST: &str =
    "use crate::cli::f;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn it() {}\n}\n";

fn owner_case() -> Vec<(String, String)> {
    owned(&[
        (
            "src/lib.rs",
            "#[path = \"lib_cli.rs\"]\nmod cli;\n#[path = \"imp\"]\nmod i {\n    pub mod user;\n}\n",
        ),
        (
            "src/main.rs",
            "#[path = \"bin_cli.rs\"]\nmod cli;\nfn main() {}\n",
        ),
        ("src/lib_cli.rs", FN_F),
        ("src/bin_cli.rs", FN_F),
        ("src/imp/user.rs", USER_WITH_TEST),
    ])
}

fn owner_selects(task: &[&str]) {
    let repo = committed(&owner_case());
    for changed in ["src/bin_cli.rs", "src/lib_cli.rs"] {
        let selected = selection(repo.path(), task, changed);
        assert!(
            selected.contains(&full("src/imp/user.rs")),
            "a change of {changed} must select src/imp/user.rs, got {selected:?}"
        );
    }
}

#[test]
fn inline_path_module_does_not_drop_an_owner_default_task() {
    owner_selects(DEFAULT_TASK);
}

#[test]
fn inline_path_module_does_not_drop_an_owner_test_task() {
    owner_selects(TEST_TASK);
}

#[test]
fn inline_path_module_keeps_the_edges_of_main_and_adds_the_inline_edge() {
    let repo = committed(&owner_case());
    let user = edges_of(repo.path(), "crates/fixture/src/imp/user.rs");
    for target in ["src/bin_cli.rs", "src/lib_cli.rs"] {
        assert!(
            user.iter()
                .any(|edge| edge.0 == full(target) && edge.1 == "Resolved"),
            "missing edge to {target}: {user:?}"
        );
    }
    let lib = edges_of(repo.path(), "crates/fixture/src/lib.rs");
    assert!(
        lib.iter()
            .any(|edge| edge.0 == full("src/imp/user.rs") && edge.1 == "Resolved"),
        "missing inline edge: {lib:?}"
    );
}

fn deep_case(depth: usize, users: usize, per_user: usize, path: bool) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut lib = String::new();
    if path {
        lib.push_str("#[path = \"z.rs\"]\nmod z;\n");
    } else {
        lib.push_str("mod z;\n");
    }
    lib.push_str("pub mod a;\n");
    for user in 0..users {
        lib.push_str(&format!("mod u{user};\n"));
    }
    files.push(("src/lib.rs".to_string(), lib));
    files.push(("src/z.rs".to_string(), String::new()));
    let mut dir = "src/a".to_string();
    for _ in 1..depth {
        files.push((format!("{dir}.rs"), "pub mod a;\n".to_string()));
        dir.push_str("/a");
    }
    files.push((format!("{dir}.rs"), FN_F.to_string()));
    let prefix = "a::".repeat(depth);
    for user in 0..users {
        let uses: String = (0..per_user)
            .map(|item| format!("use crate::{prefix}X{user}_{item};\n"))
            .collect();
        files.push((format!("src/u{user}.rs"), uses));
    }
    files
}

fn best_of_three(root: &Path, task: &[&str]) -> Duration {
    (0..3)
        .map(|_| {
            let start = Instant::now();
            selection_within(
                root,
                task,
                "crates/fixture/src/lib.rs",
                Duration::from_secs(300),
            )
            .expect("soll finished");
            start.elapsed()
        })
        .min()
        .expect("three runs")
}

fn growth_within_twice(depth: usize, users: usize, per_user: usize) {
    let plain = committed(&deep_case(depth, users, per_user, false));
    let with_path = committed(&deep_case(depth, users, per_user, true));
    let base = best_of_three(plain.path(), TEST_TASK).max(Duration::from_millis(200));
    let grown = best_of_three(with_path.path(), TEST_TASK);
    assert!(
        grown <= base * 2,
        "depth {depth}: {grown:?} with an unrelated #[path] against {base:?} without it"
    );
}

#[test]
fn unrelated_path_module_keeps_the_run_time_at_depth_40() {
    growth_within_twice(40, 300, 10);
}

#[test]
fn unrelated_path_module_keeps_the_run_time_at_depth_100() {
    growth_within_twice(100, 60, 10);
}

fn colons_case() -> Vec<(String, String)> {
    owned(&[
        (
            "src/lib.rs",
            "#[path = \"lib_cli.rs\"]\nmod cli;\n#[path = \"a::b\"]\nmod i {\n    pub mod user;\n}\n",
        ),
        (
            "src/main.rs",
            "#[path = \"bin_cli.rs\"]\nmod cli;\nmod other;\nfn main() {}\n",
        ),
        ("src/other.rs", ""),
        ("src/lib_cli.rs", FN_F),
        ("src/bin_cli.rs", FN_F),
        ("src/i/user.rs", USER_WITH_TEST),
    ])
}

fn colons_path_selects_the_owner_of_main(task: &[&str]) {
    let repo = committed(&colons_case());
    let selected = selection(repo.path(), task, "src/bin_cli.rs");
    assert!(
        selected.contains(&full("src/i/user.rs")),
        "a change of src/bin_cli.rs must select src/i/user.rs, got {selected:?}"
    );
    assert_eq!(selected.len(), 3, "got {selected:?}");
}

#[test]
fn inline_path_with_colons_keeps_the_owner_of_main_default_task() {
    colons_path_selects_the_owner_of_main(DEFAULT_TASK);
}

#[test]
fn inline_path_with_colons_keeps_the_owner_of_main_test_task() {
    colons_path_selects_the_owner_of_main(TEST_TASK);
}

#[test]
fn inline_path_with_colons_keeps_the_edges_of_main_and_adds_no_inline_edge() {
    let repo = committed(&colons_case());
    let user = edges_of(repo.path(), "crates/fixture/src/i/user.rs");
    for target in ["src/bin_cli.rs", "src/lib_cli.rs"] {
        assert!(
            user.iter()
                .any(|edge| edge.0 == full(target) && edge.1 == "Resolved"),
            "missing edge to {target}: {user:?}"
        );
    }
    let lib = edges_of(repo.path(), "crates/fixture/src/lib.rs");
    assert!(
        !lib.iter().any(|edge| edge.0 == full("src/i/user.rs")),
        "unexpected inline edge: {lib:?}"
    );
}
