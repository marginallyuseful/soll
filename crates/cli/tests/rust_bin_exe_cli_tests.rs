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
fn use_in_an_inline_module_of_a_test_selects_it_for_a_change_of_the_library_module() {
    assert_change_selects(
        &[(
            "alpha/tests/inline_use.rs",
            "mod m {\n    use alpha::dep::a;\n\n    #[test]\n    fn t() {\n        assert_eq!(a(), 1);\n    }\n}\n",
        )],
        "alpha/src/dep.rs",
        "alpha/tests/inline_use.rs",
    );
}

#[test]
fn super_use_in_a_nested_inline_module_selects_the_test_for_a_change_of_the_helper() {
    assert_change_selects(
        &[
            (
                "alpha/tests/nested_super.rs",
                "mod helper;\n\nmod m {\n    mod n {\n        use super::super::helper::h;\n\n        #[test]\n        fn t() {\n            h();\n        }\n    }\n}\n",
            ),
            ("alpha/tests/helper.rs", "pub fn h() {}\n"),
        ],
        "alpha/tests/helper.rs",
        "alpha/tests/nested_super.rs",
    );
}

#[test]
fn file_module_in_an_inline_module_of_a_test_selects_it_for_a_change_of_the_file() {
    assert_change_selects(
        &[
            (
                "alpha/tests/inline_file.rs",
                "mod m {\n    mod file_mod;\n\n    #[test]\n    fn t() {\n        file_mod::f();\n    }\n}\n",
            ),
            ("alpha/tests/m/file_mod.rs", "pub fn f() {}\n"),
        ],
        "alpha/tests/m/file_mod.rs",
        "alpha/tests/inline_file.rs",
    );
}

#[test]
fn file_module_in_a_nested_inline_module_selects_the_test_for_a_change_of_the_file() {
    assert_change_selects(
        &[
            (
                "alpha/tests/nested_file.rs",
                "mod m {\n    mod n {\n        mod deep;\n\n        #[test]\n        fn t() {\n            deep::f();\n        }\n    }\n}\n",
            ),
            ("alpha/tests/m/n/deep.rs", "pub fn f() {}\n"),
        ],
        "alpha/tests/m/n/deep.rs",
        "alpha/tests/nested_file.rs",
    );
}

#[test]
fn file_module_in_an_inline_module_of_a_library_file_selects_the_file_for_a_change_of_the_module() {
    assert_change_selects(
        &[
            ("alpha/src/lib.rs", "pub mod dep;\nmod unit;\n"),
            (
                "alpha/src/unit.rs",
                "mod m {\n    mod f;\n\n    #[test]\n    fn t() {\n        f::g();\n    }\n}\n",
            ),
            ("alpha/src/unit/m/f.rs", "pub fn g() {}\n"),
        ],
        "alpha/src/unit/m/f.rs",
        "alpha/src/unit.rs",
    );
}
