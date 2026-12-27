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

fn assert_selects(files: &[(&str, &str)], task: &[&str], changed: &str, user: &str) {
    let repo = committed(&owned(files));
    let selected = selection(repo.path(), task, changed);
    assert!(
        selected.contains(&full(user)),
        "a change of {changed} must select {user}, got {selected:?}"
    );
}

fn variant_chain(depth: usize) -> Vec<(String, String)> {
    let declare = |level: usize| {
        format!(
            "#[cfg(unix)]\n#[path = \"l{level}_a.rs\"]\npub mod m;\n#[cfg(not(unix))]\n#[path = \"l{level}_b.rs\"]\npub mod m;\n"
        )
    };
    let mut files = vec![
        (
            "src/lib.rs".to_string(),
            format!("{}pub mod u;\n", declare(1)),
        ),
        (
            "src/u.rs".to_string(),
            format!("use crate::{}X;\n{TESTS}", "m::".repeat(depth)),
        ),
    ];
    for level in 1..=depth {
        let body = if level == depth {
            "pub struct X;\n".to_string()
        } else {
            declare(level + 1)
        };
        for variant in ["a", "b"] {
            files.push((format!("src/l{level}_{variant}.rs"), body.clone()));
        }
    }
    files
}

fn growth(depth: usize, task: &[&str]) {
    let repo = committed(&variant_chain(depth));
    let changed = format!("crates/fixture/src/l{depth}_a.rs");
    let started = Instant::now();
    let selected = selection_within(repo.path(), task, &changed, Duration::from_secs(60))
        .unwrap_or_else(|| panic!("depth {depth}: no answer within 60 s"));
    assert!(
        selected.contains(&full("src/u.rs")),
        "depth {depth}: a change of the last file must select the user, got {selected:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "depth {depth}: {:?}",
        started.elapsed()
    );
}

#[test]
fn cfg_variant_chain_of_depth_16_ends_default_task() {
    growth(16, DEFAULT_TASK);
}

#[test]
fn cfg_variant_chain_of_depth_16_ends_test_task() {
    growth(16, TEST_TASK);
}

#[test]
fn cfg_variant_chain_of_depth_40_ends_default_task() {
    growth(40, DEFAULT_TASK);
}

#[test]
fn cfg_variant_chain_of_depth_40_ends_test_task() {
    growth(40, TEST_TASK);
}

const INLINE_LIB: &str = "#[path = \"custom\"]\nmod i {\n    pub mod leaf;\n}\nmod u;\n";

fn inline_only(task: &[&str]) {
    assert_selects(
        &[
            ("src/lib.rs", INLINE_LIB),
            ("src/custom/leaf.rs", "pub fn f() {}\n"),
            ("src/i/leaf.rs", "pub fn f() {}\n"),
            ("src/u.rs", &format!("use crate::i::leaf::f;\n{TESTS}")),
        ],
        task,
        "src/custom/leaf.rs",
        "src/u.rs",
    );
}

#[test]
fn inline_path_module_without_other_path_attribute_selects_the_user_default_task() {
    inline_only(DEFAULT_TASK);
}

#[test]
fn inline_path_module_without_other_path_attribute_selects_the_user_test_task() {
    inline_only(TEST_TASK);
}

fn split_roots() -> Vec<(String, String)> {
    let mut lib = "mod config;\n".to_string();
    let mut files = vec![
        ("src/config.rs".to_string(), "pub struct C;\n".to_string()),
        (
            "src/main.rs".to_string(),
            "#[path = \"bin_config.rs\"]\nmod config;\n#[tokio::main]\nasync fn main() {}\n"
                .to_string(),
        ),
        (
            "src/bin_config.rs".to_string(),
            "pub struct C;\n".to_string(),
        ),
    ];
    for index in 0..6 {
        lib.push_str(&format!("mod u{index};\n"));
        files.push((
            format!("src/u{index}.rs"),
            format!("use crate::config::C;\n{TESTS}"),
        ));
    }
    files.push(("src/lib.rs".to_string(), lib));
    files
}

fn library_users_ignore_binary_module(task: &[&str]) {
    let repo = committed(&split_roots());
    let selected = selection(repo.path(), task, "src/bin_config.rs");
    let expected: BTreeSet<String> = ["src/bin_config.rs", "src/main.rs"]
        .iter()
        .map(|path| full(path))
        .collect();
    assert_eq!(selected, expected);
}

#[test]
fn library_users_ignore_a_module_only_the_binary_declares_default_task() {
    library_users_ignore_binary_module(DEFAULT_TASK);
}

#[test]
fn library_users_ignore_a_module_only_the_binary_declares_test_task() {
    library_users_ignore_binary_module(TEST_TASK);
}

#[test]
fn library_user_keeps_the_edge_of_main() {
    let repo = committed(&split_roots());
    let edges = edges_of(repo.path(), "crates/fixture/src/u0.rs");
    assert!(
        edges
            .iter()
            .any(|edge| edge.0 == full("src/config.rs") && edge.1 == "Resolved"),
        "{edges:?}"
    );
}

fn shared_roots() -> Vec<(String, String)> {
    owned(&[
        ("src/lib.rs", "mod config;\nmod shared;\n"),
        ("src/config.rs", "pub struct C;\n"),
        (
            "src/main.rs",
            "#[path = \"bin_config.rs\"]\nmod config;\nmod shared;\n#[tokio::main]\nasync fn main() {}\n",
        ),
        ("src/bin_config.rs", "pub struct C;\n"),
        ("src/shared.rs", &format!("use crate::config::C;\n{TESTS}")),
    ])
}

fn shared_file(task: &[&str], changed: &str) {
    let repo = committed(&shared_roots());
    let selected = selection(repo.path(), task, changed);
    assert!(
        selected.contains(&full("src/shared.rs")),
        "a change of {changed} must select the file that both roots include, got {selected:?}"
    );
}

#[test]
fn file_of_both_roots_keeps_the_library_edge_default_task() {
    shared_file(DEFAULT_TASK, "src/config.rs");
}

#[test]
fn file_of_both_roots_keeps_the_library_edge_test_task() {
    shared_file(TEST_TASK, "src/config.rs");
}

#[test]
fn file_of_both_roots_gets_the_binary_edge_default_task() {
    shared_file(DEFAULT_TASK, "src/bin_config.rs");
}

#[test]
fn file_of_both_roots_gets_the_binary_edge_test_task() {
    shared_file(TEST_TASK, "src/bin_config.rs");
}

const CFG_IF_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ncfg-if = \"1\"\n";

fn hidden_declaration(main_tail: &str, with_decls: bool) -> Vec<(String, String)> {
    let mut files = owned(&[
        (
            "src/lib.rs",
            "pub mod config {\n    pub struct C;\n}\nmod shared;\n",
        ),
        ("src/bin_config.rs", "pub struct C;\n"),
        (
            "src/shared.rs",
            &format!("use crate::config::C;\npub fn f(_: C) {{}}\n{TESTS}"),
        ),
    ]);
    files.push((
        "src/main.rs".to_string(),
        format!("#[path = \"bin_config.rs\"]\nmod config;\n{main_tail}\nfn main() {{}}\n"),
    ));
    if with_decls {
        files.push(("src/decls.rs".to_string(), "mod shared;\n".to_string()));
    }
    files
}

fn hidden_declaration_kept(files: &[(String, String)], task: &[&str], expected: &[&str]) {
    let repo = committed_with(files, CFG_IF_MANIFEST);
    let selected = selection(repo.path(), task, "src/bin_config.rs");
    let expected: BTreeSet<String> = expected.iter().map(|path| full(path)).collect();
    assert_eq!(selected, expected);
}

const INCLUDE_SELECTION: &[&str] = &[
    "src/bin_config.rs",
    "src/decls.rs",
    "src/lib.rs",
    "src/main.rs",
    "src/shared.rs",
];
const MACRO_SELECTION: &[&str] = &[
    "src/bin_config.rs",
    "src/lib.rs",
    "src/main.rs",
    "src/shared.rs",
];

fn include_form() -> Vec<(String, String)> {
    hidden_declaration("include!(\"decls.rs\");", true)
}

fn cfg_if_form() -> Vec<(String, String)> {
    hidden_declaration(
        "cfg_if::cfg_if! {\n    if #[cfg(all())] {\n        mod shared;\n    }\n}",
        false,
    )
}

fn macro_rules_form() -> Vec<(String, String)> {
    hidden_declaration(
        "macro_rules! declare {\n    () => {\n        mod shared;\n    };\n}\ndeclare!();",
        false,
    )
}

#[test]
fn include_declaration_keeps_the_owners_of_main_default_task() {
    hidden_declaration_kept(&include_form(), DEFAULT_TASK, INCLUDE_SELECTION);
}

#[test]
fn include_declaration_keeps_the_owners_of_main_test_task() {
    hidden_declaration_kept(&include_form(), TEST_TASK, INCLUDE_SELECTION);
}

#[test]
fn cfg_if_declaration_keeps_the_owners_of_main_default_task() {
    hidden_declaration_kept(&cfg_if_form(), DEFAULT_TASK, MACRO_SELECTION);
}

#[test]
fn cfg_if_declaration_keeps_the_owners_of_main_test_task() {
    hidden_declaration_kept(&cfg_if_form(), TEST_TASK, MACRO_SELECTION);
}

#[test]
fn macro_rules_declaration_keeps_the_owners_of_main_default_task() {
    hidden_declaration_kept(&macro_rules_form(), DEFAULT_TASK, MACRO_SELECTION);
}

#[test]
fn macro_rules_declaration_keeps_the_owners_of_main_test_task() {
    hidden_declaration_kept(&macro_rules_form(), TEST_TASK, MACRO_SELECTION);
}

#[test]
fn unresolved_use_keeps_the_edge_of_main() {
    let repo = committed_with(&include_form(), CFG_IF_MANIFEST);
    let edges = edges_of(repo.path(), "crates/fixture/src/shared.rs");
    assert!(
        edges
            .iter()
            .any(|edge| edge.0 == full("src/bin_config.rs") && edge.1 == "Resolved"),
        "{edges:?}"
    );
}

fn reexport_user() -> Vec<(String, String)> {
    owned(&[
        (
            "src/lib.rs",
            "pub mod cli {\n    pub fn f() {}\n}\nmod u;\n#[path = \"x.rs\"]\nmod x;\n",
        ),
        (
            "src/main.rs",
            "macro_rules! declare {\n    ($($item:item)*) => { $($item)* };\n}\n#[path = \"c.rs\"]\nmod cli;\ndeclare! { mod u; }\nfn main() {}\n",
        ),
        ("src/c.rs", "pub fn f() {}\n"),
        ("src/x.rs", "pub fn g() {}\n"),
        ("src/u.rs", &format!("use crate::cli::f;\npub fn h() {{ f() }}\n{TESTS}")),
    ])
}

fn reexport_user_kept(task: &[&str]) {
    let repo = committed(&reexport_user());
    let selected = selection(repo.path(), task, "src/c.rs");
    let expected: BTreeSet<String> = ["src/c.rs", "src/lib.rs", "src/main.rs", "src/u.rs"]
        .iter()
        .map(|path| full(path))
        .collect();
    assert_eq!(selected, expected);
}

#[test]
fn unreadable_root_reexport_user_keeps_the_owners_of_main_default_task() {
    reexport_user_kept(DEFAULT_TASK);
}

#[test]
fn unreadable_root_reexport_user_keeps_the_owners_of_main_test_task() {
    reexport_user_kept(TEST_TASK);
}
