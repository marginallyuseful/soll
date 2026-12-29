use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const PACKAGE: &str = "[package]\nname = \"rootp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const QUEUE: &str = "pub fn f() -> i32 {\n    1\n}\n\n#[cfg(test)]\nmod tests;\n";
const GLOB_TESTS: &str = "use super::*;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n";

#[derive(Clone, Copy, Debug)]
enum Layout {
    RootPackage,
    RootPackageWithMembers,
    MemberCrate,
}

const LAYOUTS: [Layout; 3] = [
    Layout::RootPackage,
    Layout::RootPackageWithMembers,
    Layout::MemberCrate,
];

impl Layout {
    fn crate_dir(self) -> &'static str {
        match self {
            Self::RootPackage | Self::RootPackageWithMembers => "",
            Self::MemberCrate => "appa/",
        }
    }

    fn manifests(self) -> Vec<(String, String)> {
        match self {
            Self::RootPackage => vec![("Cargo.toml".into(), PACKAGE.into())],
            Self::RootPackageWithMembers => vec![
                (
                    "Cargo.toml".into(),
                    format!("{PACKAGE}\n[workspace]\nmembers = [\"basec\"]\n"),
                ),
                (
                    "basec/Cargo.toml".into(),
                    "[package]\nname = \"basec\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".into(),
                ),
                ("basec/src/lib.rs".into(), "pub fn b() {}\n".into()),
            ],
            Self::MemberCrate => vec![
                (
                    "Cargo.toml".into(),
                    "[workspace]\nresolver = \"2\"\nmembers = [\"appa\"]\n".into(),
                ),
                ("appa/Cargo.toml".into(), PACKAGE.replace("rootp", "appa")),
            ],
        }
    }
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

fn repo(layout: Layout, sources: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let mut files = layout.manifests();
    for (path, content) in sources {
        files.push((format!("{}{path}", layout.crate_dir()), (*content).into()));
    }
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
    git(root, &["tag", "baseline"]);
    dir
}

fn affected(root: &Path, args: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(args)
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
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn assert_selects(layout: Layout, selected: &BTreeSet<String>, expected: &[&str], change: &str) {
    for path in expected {
        let path = format!("{}{path}", layout.crate_dir());
        assert!(
            selected.contains(&path),
            "{layout:?}: {change} must select {path}, selected: {selected:?}"
        );
    }
}

fn assert_changed_selects(sources: &[(&str, &str)], changed: &str, expected: &[&str]) {
    for layout in LAYOUTS {
        let dir = repo(layout, sources);
        let changed_path = format!("{}{changed}", layout.crate_dir());
        let selected = affected(dir.path(), &["--changed", &changed_path]);
        assert_selects(layout, &selected, expected, &format!("change of {changed}"));
    }
}

const FILE_MODULE: [(&str, &str); 4] = [
    ("src/lib.rs", "mod grp;\n"),
    ("src/grp/mod.rs", "mod queue;\n"),
    ("src/grp/queue.rs", QUEUE),
    ("src/grp/queue/tests.rs", GLOB_TESTS),
];

#[test]
fn super_glob_in_a_child_of_a_file_module_keeps_the_edge_of_main_in_each_layout() {
    assert_changed_selects(
        &FILE_MODULE,
        "src/grp/mod.rs",
        &[
            "src/lib.rs",
            "src/grp/mod.rs",
            "src/grp/queue.rs",
            "src/grp/queue/tests.rs",
        ],
    );
}

#[test]
fn super_glob_in_a_child_of_a_mod_rs_module_keeps_the_edge_of_main_in_each_layout() {
    assert_changed_selects(
        &[
            ("src/lib.rs", "mod grp;\n"),
            ("src/grp/mod.rs", "mod queue;\n"),
            ("src/grp/queue/mod.rs", QUEUE),
            ("src/grp/queue/tests.rs", GLOB_TESTS),
        ],
        "src/grp/mod.rs",
        &["src/grp/queue/mod.rs", "src/grp/queue/tests.rs"],
    );
}

#[test]
fn super_item_use_in_a_child_of_a_file_module_keeps_the_edge_of_main_in_each_layout() {
    assert_changed_selects(
        &[
            ("src/lib.rs", "mod grp;\n"),
            ("src/grp/mod.rs", "mod c;\nmod queue;\n"),
            ("src/grp/c.rs", "pub fn g() -> i32 {\n    2\n}\n"),
            ("src/grp/queue.rs", QUEUE),
            (
                "src/grp/queue/tests.rs",
                "use super::c;\n\n#[test]\nfn t() {\n    assert_eq!(c::g(), 2);\n}\n",
            ),
        ],
        "src/grp/c.rs",
        &["src/grp/queue.rs", "src/grp/queue/tests.rs"],
    );
}

fn assert_base_change_selects(change: &[&[&str]], expected: &[&str], name: &str) {
    for layout in LAYOUTS {
        let dir = repo(layout, &FILE_MODULE);
        let root = dir.path();
        for args in change {
            let args: Vec<String> = args
                .iter()
                .map(|arg| {
                    if arg.starts_with("src/") {
                        format!("{}{arg}", layout.crate_dir())
                    } else {
                        (*arg).to_string()
                    }
                })
                .collect();
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            git(root, &args);
        }
        git(root, &["commit", "-m", name]);
        let selected = affected(root, &["--base", "baseline"]);
        assert_selects(layout, &selected, expected, name);
    }
}

#[test]
fn deletion_of_the_parent_mod_rs_with_a_base_keeps_the_edge_of_main_in_each_layout() {
    assert_base_change_selects(
        &[&["rm", "-q", "src/grp/mod.rs"]],
        &["src/grp/queue.rs", "src/grp/queue/tests.rs"],
        "deletion of src/grp/mod.rs",
    );
}

#[test]
fn rename_of_the_parent_mod_rs_with_a_base_keeps_the_edge_of_main_in_each_layout() {
    assert_base_change_selects(
        &[&["mv", "src/grp/mod.rs", "src/grp_moved.rs"]],
        &["src/grp/queue.rs", "src/grp/queue/tests.rs"],
        "rename of src/grp/mod.rs",
    );
}
