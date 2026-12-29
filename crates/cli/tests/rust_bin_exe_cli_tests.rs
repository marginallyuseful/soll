use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const BASE_FILES: [(&str, &str); 9] = [
    (
        "Cargo.toml",
        "[workspace]\nresolver = \"2\"\nmembers = [\"alpha\"]\n",
    ),
    (
        "alpha/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("alpha/src/lib.rs", "pub mod dep;\n"),
    ("alpha/src/dep.rs", "pub fn a() -> i32 {\n    1\n}\n"),
    (
        "alpha/src/main.rs",
        "mod cli;\n\nfn main() {\n    cli::run();\n}\n",
    ),
    ("alpha/src/cli.rs", "pub fn run() {}\n"),
    (
        "alpha/tests/bin_exe.rs",
        "#[test]\nfn runs() {\n    let out = std::process::Command::new(env!(\"CARGO_BIN_EXE_alpha\"))\n        .output()\n        .unwrap();\n    assert!(out.status.success());\n}\n",
    ),
    ("alpha/tests/plain.rs", "#[test]\nfn plain() {\n    assert_eq!(1, 1);\n}\n"),
    (
        "alpha/tests/manifest_dir.rs",
        "#[test]\nfn dir() {\n    let _ = env!(\"CARGO_MANIFEST_DIR\");\n}\n",
    ),
];

const HYPHENATED_PACKAGE_FILES: [(&str, &str); 4] = [
    (
        "alpha/Cargo.toml",
        "[package]\nname = \"alpha-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [[bin]]\nname = \"alpha-tool\"\npath = \"src/bin/tool.rs\"\n",
    ),
    (
        "alpha/src/bin/tool.rs",
        "use alpha_pkg::dep::a;\n\nfn main() {\n    a();\n}\n",
    ),
    (
        "alpha/tests/bin_exe.rs",
        "#[test]\nfn runs() {\n    let _ = std::process::Command::new(env!(\"CARGO_BIN_EXE_alpha-pkg\"));\n}\n",
    ),
    (
        "alpha/tests/spawns_tool.rs",
        "#[test]\nfn runs() {\n    let _ = env!(\"CARGO_BIN_EXE_alpha-tool\");\n}\n",
    ),
];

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

fn workspace(overrides: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let mut files: Vec<(&str, &str)> = BASE_FILES
        .iter()
        .copied()
        .filter(|(path, _)| !overrides.iter().any(|(over, _)| over == path))
        .collect();
    files.extend_from_slice(overrides);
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

fn selection(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--task", "test", "--changed", changed])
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

fn assert_change_selects(overrides: &[(&str, &str)], changed: &str, selected_file: &str) {
    let repo = workspace(overrides);
    let selected = selection(repo.path(), changed);
    assert!(
        selected.contains(selected_file),
        "change of {changed} must select {selected_file}, selected: {selected:?}"
    );
}

fn assert_change_skips(overrides: &[(&str, &str)], changed: &str, skipped_file: &str) {
    let repo = workspace(overrides);
    let selected = selection(repo.path(), changed);
    assert!(
        !selected.contains(skipped_file),
        "change of {changed} must not select {skipped_file}, selected: {selected:?}"
    );
}

#[test]
fn bin_exe_test_is_selected_for_a_change_of_the_main_file() {
    assert_change_selects(&[], "alpha/src/main.rs", "alpha/tests/bin_exe.rs");
}

#[test]
fn bin_exe_test_is_selected_for_a_change_of_a_module_of_the_binary() {
    assert_change_selects(&[], "alpha/src/cli.rs", "alpha/tests/bin_exe.rs");
}

#[test]
fn bin_exe_test_is_selected_for_a_change_of_the_library_that_the_binary_imports() {
    assert_change_selects(
        &[(
            "alpha/src/main.rs",
            "use alpha::dep::a;\n\nfn main() {\n    a();\n}\n",
        )],
        "alpha/src/dep.rs",
        "alpha/tests/bin_exe.rs",
    );
}

#[test]
fn bin_exe_through_option_env_selects_the_test_for_a_change_of_the_main_file() {
    assert_change_selects(
        &[(
            "alpha/tests/bin_exe.rs",
            "#[test]\nfn runs() {\n    let exe = option_env!(\"CARGO_BIN_EXE_alpha\");\n    assert!(exe.is_some());\n}\n",
        )],
        "alpha/src/main.rs",
        "alpha/tests/bin_exe.rs",
    );
}

#[test]
fn bin_exe_in_a_helper_module_selects_the_test_that_declares_the_helper() {
    assert_change_selects(
        &[
            (
                "alpha/tests/uses_helper.rs",
                "mod common;\n\n#[test]\nfn runs() {\n    common::run_alpha();\n}\n",
            ),
            (
                "alpha/tests/common/mod.rs",
                "pub fn run_alpha() {\n    let _ = std::process::Command::new(env!(\"CARGO_BIN_EXE_alpha\")).output();\n}\n",
            ),
        ],
        "alpha/src/main.rs",
        "alpha/tests/uses_helper.rs",
    );
}

#[test]
fn bin_exe_in_a_macro_rules_body_selects_the_test_for_a_change_of_the_main_file() {
    assert_change_selects(
        &[(
            "alpha/tests/uses_macro.rs",
            "macro_rules! exe {\n    () => {\n        env!(\"CARGO_BIN_EXE_alpha\")\n    };\n}\n\n#[test]\nfn runs() {\n    let _ = std::process::Command::new(exe!()).output();\n}\n",
        )],
        "alpha/src/main.rs",
        "alpha/tests/uses_macro.rs",
    );
}

#[test]
fn bin_exe_of_a_bin_directory_file_selects_the_test_for_a_change_of_that_file() {
    assert_change_selects(
        &[
            ("alpha/src/bin/second.rs", "fn main() {}\n"),
            (
                "alpha/tests/second.rs",
                "#[test]\nfn runs() {\n    let _ = env!(\"CARGO_BIN_EXE_second\");\n}\n",
            ),
        ],
        "alpha/src/bin/second.rs",
        "alpha/tests/second.rs",
    );
}

#[test]
fn bin_exe_of_a_bin_section_path_selects_the_test_for_a_change_of_that_path() {
    assert_change_selects(
        &[
            (
                "alpha/Cargo.toml",
                "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [[bin]]\nname = \"my-tool\"\npath = \"tools/entry.rs\"\n",
            ),
            ("alpha/tools/entry.rs", "fn main() {}\n"),
            (
                "alpha/tests/tool.rs",
                "#[test]\nfn runs() {\n    let _ = env!(\"CARGO_BIN_EXE_my-tool\");\n}\n",
            ),
        ],
        "alpha/tools/entry.rs",
        "alpha/tests/tool.rs",
    );
}

#[test]
fn test_without_a_bin_exe_is_not_selected_for_a_change_of_the_main_file() {
    assert_change_skips(&[], "alpha/src/main.rs", "alpha/tests/plain.rs");
}

#[test]
fn test_with_another_env_macro_is_not_selected_for_a_change_of_the_main_file() {
    assert_change_skips(&[], "alpha/src/main.rs", "alpha/tests/manifest_dir.rs");
}

#[test]
fn bin_exe_of_another_binary_is_not_selected_for_a_change_of_the_main_file() {
    assert_change_skips(
        &[
            ("alpha/src/bin/second.rs", "fn main() {}\n"),
            (
                "alpha/tests/second.rs",
                "#[test]\nfn runs() {\n    let _ = env!(\"CARGO_BIN_EXE_second\");\n}\n",
            ),
        ],
        "alpha/src/main.rs",
        "alpha/tests/second.rs",
    );
}

#[test]
fn bin_exe_of_a_named_binary_selects_the_test_that_spawns_it_for_a_change_of_the_binary() {
    let repo = workspace(&HYPHENATED_PACKAGE_FILES);
    let selected = selection(repo.path(), "alpha/src/bin/tool.rs");
    assert!(
        selected.contains("alpha/tests/spawns_tool.rs"),
        "{selected:?}"
    );
    assert!(!selected.contains("alpha/tests/bin_exe.rs"), "{selected:?}");
    assert!(!selected.contains("alpha/tests/plain.rs"), "{selected:?}");
}

#[test]
fn bin_exe_of_the_default_binary_of_a_hyphenated_package_selects_the_test_for_a_change_of_main() {
    let repo = workspace(&HYPHENATED_PACKAGE_FILES);
    let selected = selection(repo.path(), "alpha/src/main.rs");
    assert!(selected.contains("alpha/tests/bin_exe.rs"), "{selected:?}");
    assert!(
        !selected.contains("alpha/tests/spawns_tool.rs"),
        "{selected:?}"
    );
}

#[test]
fn bin_exe_of_a_named_binary_selects_the_test_for_a_change_of_a_library_module_it_imports() {
    let repo = workspace(&HYPHENATED_PACKAGE_FILES);
    let selected = selection(repo.path(), "alpha/src/dep.rs");
    assert!(
        selected.contains("alpha/tests/spawns_tool.rs"),
        "{selected:?}"
    );
    assert!(!selected.contains("alpha/tests/plain.rs"), "{selected:?}");
}

const CONCAT_ADMIN_FILES: [(&str, &str); 2] = [
    ("alpha/src/bin/alpha-admin.rs", "fn main() {}\n"),
    (
        "alpha/tests/spawns_admin.rs",
        "#[test]\nfn runs() {\n    let _ = env!(concat!(\"CARGO_BIN_EXE_alpha\", \"-admin\"));\n}\n",
    ),
];

#[test]
fn bin_exe_name_joined_by_concat_selects_the_test_for_a_change_of_the_named_binary() {
    let repo = workspace(&CONCAT_ADMIN_FILES);
    let selected = selection(repo.path(), "alpha/src/bin/alpha-admin.rs");
    assert!(
        selected.contains("alpha/tests/spawns_admin.rs"),
        "{selected:?}"
    );
    assert!(!selected.contains("alpha/tests/plain.rs"), "{selected:?}");
}

#[test]
fn bin_exe_name_joined_by_concat_keeps_the_edge_of_main_to_the_binary_of_its_first_part() {
    let repo = workspace(&CONCAT_ADMIN_FILES);
    let selected = selection(repo.path(), "alpha/src/main.rs");
    assert!(
        selected.contains("alpha/tests/spawns_admin.rs"),
        "{selected:?}"
    );
}

#[test]
fn concat_of_a_name_that_is_not_a_binary_does_not_select_the_test_for_a_change_of_a_binary() {
    let repo = workspace(&[
        ("alpha/src/bin/alpha-admin.rs", "fn main() {}\n"),
        (
            "alpha/tests/dir_concat.rs",
            "#[test]\nfn dir() {\n    let _ = env!(concat!(\"CARGO_MANIFEST\", \"_DIR\"));\n}\n",
        ),
    ]);
    let selected = selection(repo.path(), "alpha/src/bin/alpha-admin.rs");
    assert!(
        !selected.contains("alpha/tests/dir_concat.rs"),
        "{selected:?}"
    );
}
