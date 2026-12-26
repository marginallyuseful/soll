use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const MANIFEST: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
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
        .args(["affected", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll output was not valid JSON: {error}\n{stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn assert_selects(files: &[(&str, &str)], changed: &str, selected: &str) {
    let repo = repository(files);
    let found = selection(repo.path(), changed);
    assert!(
        found.contains(selected),
        "change of {changed} must select {selected}, selected: {found:?}"
    );
}

fn assert_does_not_select(files: &[(&str, &str)], changed: &str, unselected: &str) {
    let repo = repository(files);
    let found = selection(repo.path(), changed);
    assert!(
        !found.contains(unselected),
        "change of {changed} must not select {unselected}, selected: {found:?}"
    );
}

const F: &str = "pub fn f() {}\n";

#[test]
fn a_path_in_a_cfg_attr_selects_the_declaring_file() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(all(), path = \"x.rs\")]\nmod b;\n",
        ),
        ("src/x.rs", F),
        ("src/b.rs", F),
    ];
    assert_selects(&files, "src/x.rs", "src/lib.rs");
    assert_selects(&files, "src/b.rs", "src/lib.rs");
}

#[test]
fn a_path_in_a_cfg_attr_in_a_nested_module_selects_the_declaring_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "pub mod n;\n"),
        ("src/n.rs", "#[cfg_attr(all(), path = \"x.rs\")]\nmod b;\n"),
        ("src/x.rs", F),
        ("src/n/x.rs", F),
        ("src/n/b.rs", F),
    ];
    assert_selects(&files, "src/x.rs", "src/n.rs");
    assert_does_not_select(&files, "src/n/x.rs", "src/n.rs");
    assert_selects(&files, "src/n/b.rs", "src/n.rs");
}

#[test]
fn a_mod_in_a_file_loaded_by_path_resolves_from_the_folder_of_that_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "#[path = \"p/q.rs\"]\nmod a;\n"),
        ("src/p/q.rs", "mod c;\n"),
        ("src/p/c.rs", F),
        ("src/p/q/c.rs", F),
    ];
    assert_selects(&files, "src/p/c.rs", "src/p/q.rs");
    assert_selects(&files, "src/p/q/c.rs", "src/p/q.rs");
}

#[test]
fn a_mod_in_a_nested_file_loaded_by_path_resolves_from_the_folder_of_that_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "pub mod n;\n"),
        ("src/n.rs", "#[path = \"deep/p/q.rs\"]\nmod a;\n"),
        ("src/deep/p/q.rs", "mod c;\n"),
        ("src/deep/p/c.rs", F),
        ("src/deep/p/q/c.rs", F),
    ];
    assert_selects(&files, "src/deep/p/c.rs", "src/deep/p/q.rs");
    assert_selects(&files, "src/deep/p/q/c.rs", "src/deep/p/q.rs");
}

#[test]
fn an_inline_mod_in_a_file_loaded_by_path_resolves_from_the_folder_of_that_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "#[path = \"p/q.rs\"]\nmod a;\n"),
        ("src/p/q.rs", "mod inner {\n    mod c;\n}\n"),
        ("src/p/inner/c.rs", F),
        ("src/p/q/inner/c.rs", F),
    ];
    assert_selects(&files, "src/p/inner/c.rs", "src/p/q.rs");
    assert_selects(&files, "src/p/q/inner/c.rs", "src/p/q.rs");
}

#[test]
fn an_inline_mod_with_a_path_in_a_file_loaded_by_path_resolves_from_the_inline_folder() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "#[path = \"p/q.rs\"]\nmod a;\n"),
        (
            "src/p/q.rs",
            "mod inner {\n    #[path = \"z.rs\"]\n    mod c;\n}\n",
        ),
        ("src/p/inner/z.rs", F),
        ("src/p/z.rs", F),
        ("src/p/q/inner/z.rs", F),
    ];
    assert_selects(&files, "src/p/inner/z.rs", "src/p/q.rs");
    assert_does_not_select(&files, "src/p/z.rs", "src/p/q.rs");
    assert_selects(&files, "src/p/q/inner/z.rs", "src/p/q.rs");
}

#[test]
fn an_inline_mod_with_a_path_after_a_comment_in_a_file_loaded_by_path_resolves_from_the_inline_folder(
) {
    let files = [
        MANIFEST,
        ("src/lib.rs", "#[path = \"p/q.rs\"]\nmod a;\n"),
        (
            "src/p/q.rs",
            "mod inner {\n    // note\n    #[path = \"z.rs\"]\n    mod c;\n}\n",
        ),
        ("src/p/inner/z.rs", F),
        ("src/p/q/inner/z.rs", F),
    ];
    assert_selects(&files, "src/p/inner/z.rs", "src/p/q.rs");
    assert_selects(&files, "src/p/q/inner/z.rs", "src/p/q.rs");
}

#[test]
fn a_cfg_attr_path_keeps_the_default_file_of_the_mod() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(windows, path = \"windows.rs\")]\nmod sys;\n",
        ),
        ("src/sys.rs", F),
        ("src/windows.rs", F),
    ];
    assert_selects(&files, "src/sys.rs", "src/lib.rs");
    assert_selects(&files, "src/windows.rs", "src/lib.rs");
}

#[test]
fn a_cfg_attr_path_keeps_the_default_mod_file_of_the_mod() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(windows, path = \"windows.rs\")]\nmod sys;\n",
        ),
        ("src/sys/mod.rs", F),
        ("src/windows.rs", F),
    ];
    assert_selects(&files, "src/sys/mod.rs", "src/lib.rs");
    assert_selects(&files, "src/windows.rs", "src/lib.rs");
}

#[test]
fn two_cfg_attr_paths_keep_the_default_file_and_select_both_targets() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(windows, path = \"windows.rs\")]\n#[cfg_attr(unix, path = \"unix.rs\")]\nmod sys;\n",
        ),
        ("src/sys.rs", F),
        ("src/windows.rs", F),
        ("src/unix.rs", F),
    ];
    assert_selects(&files, "src/sys.rs", "src/lib.rs");
    assert_selects(&files, "src/windows.rs", "src/lib.rs");
    assert_selects(&files, "src/unix.rs", "src/lib.rs");
}

#[test]
fn a_cfg_attr_path_on_an_inline_mod_keeps_the_files_of_its_mods() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(windows, path = \"w\")]\nmod sys {\n    mod c;\n}\n",
        ),
        ("src/sys/c.rs", F),
    ];
    assert_selects(&files, "src/sys/c.rs", "src/lib.rs");
}

#[test]
fn a_cfg_attr_path_in_a_test_keeps_the_default_file_of_the_mod() {
    let files = [
        MANIFEST,
        ("src/lib.rs", ""),
        (
            "tests/it.rs",
            "#[cfg_attr(unix, path = \"u.rs\")]\nmod sys;\n",
        ),
        ("tests/sys.rs", F),
        ("tests/u.rs", F),
    ];
    assert_selects(&files, "tests/sys.rs", "tests/it.rs");
    assert_selects(&files, "tests/u.rs", "tests/it.rs");
}

#[test]
fn a_file_loaded_by_path_keeps_the_module_folder_of_the_file_for_every_declarer() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "mod cli;\n"),
        ("src/cli.rs", "mod args;\n"),
        ("src/cli/args.rs", F),
        ("src/args.rs", F),
        ("build.rs", "#[path = \"src/cli.rs\"]\nmod cli;\n"),
    ];
    assert_selects(&files, "src/cli/args.rs", "build.rs");
    assert_selects(&files, "src/cli/args.rs", "src/cli.rs");
    assert_selects(&files, "src/cli/args.rs", "src/lib.rs");
    assert_selects(&files, "src/args.rs", "src/cli.rs");
    assert_selects(&files, "src/args.rs", "build.rs");
}

#[test]
fn a_file_loaded_by_path_from_a_test_keeps_the_module_folder_of_the_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "mod cli;\n"),
        ("src/cli.rs", "mod args;\n"),
        ("src/cli/args.rs", F),
        ("tests/it.rs", "#[path = \"../src/cli.rs\"]\nmod cli;\n"),
    ];
    assert_selects(&files, "src/cli/args.rs", "tests/it.rs");
    assert_selects(&files, "src/cli/args.rs", "src/lib.rs");
}

#[test]
fn a_file_loaded_by_path_from_a_bench_keeps_the_module_folder_of_the_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "mod cli;\n"),
        ("src/cli.rs", "mod args;\n"),
        ("src/cli/args.rs", F),
        ("benches/b.rs", "#[path = \"../src/cli.rs\"]\nmod cli;\n"),
    ];
    assert_selects(&files, "src/cli/args.rs", "benches/b.rs");
    assert_selects(&files, "src/cli/args.rs", "src/lib.rs");
}

#[test]
fn a_file_loaded_by_path_from_a_binary_keeps_the_module_folder_of_the_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "mod cli;\n"),
        ("src/cli.rs", "mod args;\n"),
        ("src/cli/args.rs", F),
        ("src/bin/tool.rs", "#[path = \"../cli.rs\"]\nmod cli;\n"),
    ];
    assert_selects(&files, "src/cli/args.rs", "src/bin/tool.rs");
    assert_selects(&files, "src/cli/args.rs", "src/lib.rs");
}

#[test]
fn a_cfg_attr_path_in_a_file_loaded_by_path_keeps_both_module_folders_for_its_default_file() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "mod cli;\n"),
        (
            "src/cli.rs",
            "#[cfg_attr(unix, path = \"u.rs\")]\nmod sys;\n",
        ),
        ("src/cli/sys.rs", F),
        ("src/cli/u.rs", F),
        ("src/sys.rs", F),
        ("src/u.rs", F),
        ("build.rs", "#[path = \"src/cli.rs\"]\nmod cli;\n"),
    ];
    assert_selects(&files, "src/cli/sys.rs", "src/cli.rs");
    assert_does_not_select(&files, "src/cli/u.rs", "src/cli.rs");
    assert_selects(&files, "src/sys.rs", "src/cli.rs");
    assert_selects(&files, "src/u.rs", "src/cli.rs");
}

#[test]
fn a_file_loaded_by_path_with_the_only_target_in_its_default_folder_still_resolves() {
    let files = [
        MANIFEST,
        ("src/lib.rs", "#[path = \"p/q.rs\"]\nmod a;\n"),
        ("src/p/q.rs", "mod c;\n"),
        ("src/p/q/c.rs", F),
    ];
    assert_selects(&files, "src/p/q/c.rs", "src/p/q.rs");
}

#[test]
fn a_mod_in_a_file_loaded_by_a_cfg_attr_path_resolves_from_both_module_folders() {
    let files = [
        MANIFEST,
        (
            "src/lib.rs",
            "#[cfg_attr(windows, path = \"windows.rs\")]\nmod sys;\n",
        ),
        ("src/sys.rs", F),
        ("src/windows.rs", "mod c;\n"),
        ("src/c.rs", F),
        ("src/windows/c.rs", F),
    ];
    assert_selects(&files, "src/c.rs", "src/windows.rs");
    assert_selects(&files, "src/windows/c.rs", "src/windows.rs");
}
