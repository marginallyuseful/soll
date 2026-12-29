use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const TESTED: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

type Files = Vec<(String, Option<String>)>;

fn file(path: &str, content: &str) -> (String, Option<String>) {
    (path.to_string(), Some(content.to_string()))
}

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn workspace(members: &str, extra: &str) -> String {
    format!("[workspace]\nmembers = {members}\nresolver = \"2\"\n{extra}")
}

type Entry<'a> = (&'a str, &'a str, bool, &'a [&'a str]);

fn lock(entries: &[Entry]) -> String {
    let mut out = String::from("version = 4\n");
    for (name, version, registry, dependencies) in entries {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        ));
        if *registry {
            out.push_str(&format!(
                "source = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{name}{version}\"\n"
            ));
        }
        if !dependencies.is_empty() {
            let list: Vec<String> = dependencies.iter().map(|d| format!("\"{d}\"")).collect();
            out.push_str(&format!("dependencies = [{}]\n", list.join(", ")));
        }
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

fn member(name: &str, extra: &str) -> Files {
    vec![
        file(&format!("{name}/Cargo.toml"), &package(name, extra)),
        file(&format!("{name}/src/lib.rs"), TESTED),
    ]
}

fn plain(files: Vec<Files>) -> Files {
    files.into_iter().flatten().collect()
}

const SYN_ONE: &str = "syn 1.0.109";
const SYN_TWO: &str = "syn 2.0.0";

fn syn_workspace(requirement: &str) -> Files {
    plain(vec![
        vec![file("Cargo.toml", &workspace("[\"a\", \"c\", \"d\"]", ""))],
        member(
            "a",
            &format!(
                "[dependencies]\nsyn = {{ version = \"{requirement}\", features = [\"full\"] }}\n"
            ),
        ),
        member("c", "[dependencies]\nsyn = \"2\"\n"),
        member("d", "[dependencies]\nsyn = \"1\"\n"),
    ])
}

fn syn_lock(a_uses: &str) -> Files {
    vec![file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &[a_uses]),
            ("c", "0.1.0", false, &[SYN_TWO]),
            ("d", "0.1.0", false, &[SYN_ONE]),
            ("syn", "1.0.109", true, &[]),
            ("syn", "2.0.0", true, &[]),
        ]),
    )]
}

#[test]
fn a_requirement_that_moves_between_two_versions_selects_the_user_of_the_other_version() {
    let mut base = syn_workspace("1");
    base.extend(syn_lock(SYN_ONE));
    let mut change = member(
        "a",
        "[dependencies]\nsyn = { version = \"2\", features = [\"full\"] }\n",
    );
    change.extend(syn_lock(SYN_TWO));
    assert_selects(&base, &change, &["d/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_requirement_inside_the_same_version_stays_unselected() {
    let mut base = syn_workspace("1");
    base.extend(syn_lock(SYN_ONE));
    let change = member(
        "a",
        "[dependencies]\nsyn = { version = \"1.0\", features = [\"full\"] }\n",
    );
    assert_selects_not(&base, &change, &["d/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_workspace_requirement_that_moves_between_two_versions_selects_the_other_user() {
    let workspace_with = |requirement: &str| {
        file(
            "Cargo.toml",
            &workspace(
                "[\"a\", \"c\", \"d\"]",
                &format!("[workspace.dependencies]\nsyn = {{ version = \"{requirement}\", features = [\"full\"] }}\n"),
            ),
        )
    };
    let mut base = vec![workspace_with("1")];
    base.extend(member("a", "[dependencies]\nsyn = { workspace = true }\n"));
    base.extend(member("c", "[dependencies]\nsyn = \"2\"\n"));
    base.extend(member("d", "[dependencies]\nsyn = \"1\"\n"));
    base.extend(syn_lock(SYN_ONE));
    let mut change = vec![workspace_with("2")];
    change.extend(syn_lock(SYN_TWO));
    assert_selects(&base, &change, &["d/src/lib.rs"]);
}

fn excluded_x(members: &str, extra: Files) -> Files {
    let mut files = vec![
        file("Cargo.toml", &workspace(members, "exclude = [\"x\"]\n")),
        file("x/Cargo.toml", &package("x", "[features]\nf = []\n")),
        file("x/src/lib.rs", "#[cfg(feature = \"f\")]\npub fn f() {}\n"),
    ];
    files.extend(extra);
    files
}

const REQUEST: &str = "[dependencies]\nx = { path = \"../x\", features = [\"f\"] }\n";
const PLAIN: &str = "[dependencies]\nx = { path = \"../x\" }\n";
const PROC_MACRO: &str = "[lib]\nproc-macro = true\n";

fn user(name: &str) -> Files {
    vec![
        file(&format!("{name}/Cargo.toml"), &package(name, PLAIN)),
        file(
            &format!("{name}/src/lib.rs"),
            &format!("pub fn u() {{ x::f() }}\n{TESTED}"),
        ),
    ]
}

#[test]
fn a_kept_request_of_a_proc_macro_does_not_cover_a_dropped_normal_request() {
    let mut base = excluded_x(
        "[\"a\", \"other\", \"pm\"]",
        plain(vec![
            member("a", REQUEST),
            user("other"),
            member("pm", &format!("{PROC_MACRO}{REQUEST}")),
        ]),
    );
    base.push(file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &["x"]),
            ("other", "0.1.0", false, &["x"]),
            ("pm", "0.1.0", false, &["x"]),
            ("x", "0.1.0", false, &[]),
        ]),
    ));
    let mut change = member("a", "");
    change.push(file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &[]),
            ("other", "0.1.0", false, &["x"]),
            ("pm", "0.1.0", false, &["x"]),
            ("x", "0.1.0", false, &[]),
        ]),
    ));
    assert_selects(&base, &change, &["other/src/lib.rs"]);
}

#[test]
fn a_kept_request_of_a_normal_library_does_not_cover_a_dropped_proc_macro_request() {
    let mut base = excluded_x(
        "[\"pa\", \"pb\", \"keep\"]",
        plain(vec![
            member("pa", &format!("{PROC_MACRO}{REQUEST}")),
            vec![
                file(
                    "pb/Cargo.toml",
                    &package("pb", &format!("{PROC_MACRO}{PLAIN}")),
                ),
                file(
                    "pb/src/lib.rs",
                    &format!("pub fn u() {{ x::f() }}\n{TESTED}"),
                ),
            ],
            member("keep", REQUEST),
        ]),
    );
    base.push(file(
        "Cargo.lock",
        &lock(&[
            ("keep", "0.1.0", false, &["x"]),
            ("pa", "0.1.0", false, &["x"]),
            ("pb", "0.1.0", false, &["x"]),
            ("x", "0.1.0", false, &[]),
        ]),
    ));
    let mut change = member("pa", PROC_MACRO);
    change.push(file(
        "Cargo.lock",
        &lock(&[
            ("keep", "0.1.0", false, &["x"]),
            ("pa", "0.1.0", false, &[]),
            ("pb", "0.1.0", false, &["x"]),
            ("x", "0.1.0", false, &[]),
        ]),
    ));
    assert_selects(&base, &change, &["pb/src/lib.rs"]);
}

fn registry_workspace() -> Files {
    plain(vec![
        vec![file("Cargo.toml", &workspace("[\"a\", \"d\"]", ""))],
        member("a", "[dependencies]\nr = \"1\"\n"),
        member("d", "[dependencies]\nx = \"1\"\n"),
    ])
}

#[test]
fn a_lock_only_version_change_selects_the_users_of_its_dependencies() {
    let mut base = registry_workspace();
    base.push(file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &["r"]),
            ("d", "0.1.0", false, &["x"]),
            ("r", "1.0.0", true, &["x"]),
            ("x", "1.0.0", true, &[]),
        ]),
    ));
    let change = vec![file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &["r"]),
            ("d", "0.1.0", false, &["x"]),
            ("r", "1.0.1", true, &["x"]),
            ("x", "1.0.0", true, &[]),
        ]),
    )];
    assert_selects(&base, &change, &["d/src/lib.rs", "a/src/lib.rs"]);
}

#[test]
fn a_lock_only_edge_move_between_two_versions_selects_both_users() {
    let mut base = syn_workspace(">=1, <3");
    base.extend(syn_lock(SYN_ONE));
    let change = syn_lock(SYN_TWO);
    assert_selects(&base, &change, &["d/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_lock_only_change_of_a_leaf_selects_only_its_users() {
    let mut base = registry_workspace();
    base.push(file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &["r"]),
            ("d", "0.1.0", false, &["x"]),
            ("r", "1.0.0", true, &[]),
            ("x", "1.0.0", true, &[]),
        ]),
    ));
    let change = vec![file(
        "Cargo.lock",
        &lock(&[
            ("a", "0.1.0", false, &["r"]),
            ("d", "0.1.0", false, &["x"]),
            ("r", "1.0.1", true, &[]),
            ("x", "1.0.0", true, &[]),
        ]),
    )];
    assert_selects(&base, &change, &["a/src/lib.rs"]);
    assert_selects_not(&base, &change, &["d/src/lib.rs"]);
}
