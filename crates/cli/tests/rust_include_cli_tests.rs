use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const MANIFEST: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);

const LIB: (&str, &str) = ("src/lib.rs", "pub mod inc;\npub mod other;\n");

const OTHER: (&str, &str) = ("src/other.rs", "pub fn other() -> u32 {\n    1\n}\n");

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

#[test]
fn a_rust_file_pulled_in_with_include_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            ("src/inc.rs", "include!(\"../shared.rs\");\n"),
            ("shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
        ],
        "shared.rs",
        "src/inc.rs",
    );
}

#[test]
fn a_file_read_with_include_str_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "pub const TEXT: &str = include_str!(\"../text.txt\");\n",
            ),
            ("text.txt", "one\n"),
        ],
        "text.txt",
        "src/inc.rs",
    );
}

#[test]
fn a_file_read_with_include_bytes_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "pub const BLOB: &[u8] = include_bytes!(\"../blob.bin\");\n",
            ),
            ("blob.bin", "abc"),
        ],
        "blob.bin",
        "src/inc.rs",
    );
}

#[test]
fn an_include_with_the_manifest_dir_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data/shared.rs\"));\n",
            ),
            ("data/shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
        ],
        "data/shared.rs",
        "src/inc.rs",
    );
}

#[test]
fn an_include_with_concat_of_two_literals_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "include!(concat!(\"../data/\", \"shared.rs\"));\n",
            ),
            ("data/shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
        ],
        "data/shared.rs",
        "src/inc.rs",
    );
}

#[test]
fn an_include_str_in_a_function_body_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "pub fn text() -> &'static str {\n    std::include_str!(\"../text.txt\")\n}\n",
            ),
            ("text.txt", "one\n"),
        ],
        "text.txt",
        "src/inc.rs",
    );
}

#[test]
fn an_include_in_a_macro_rules_body_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "macro_rules! text {\n    () => {\n        include_str!(\"../text.txt\")\n    };\n}\n",
            ),
            ("text.txt", "one\n"),
        ],
        "text.txt",
        "src/inc.rs",
    );
}

#[test]
fn an_include_of_the_out_dir_selects_the_including_file_on_a_change_of_the_build_script() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            (
                "src/inc.rs",
                "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\n",
            ),
            ("build.rs", "fn main() {}\n"),
        ],
        "build.rs",
        "src/inc.rs",
    );
}

#[test]
fn an_include_that_cannot_be_resolved_selects_the_including_file_on_a_change_in_its_package() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            ("src/inc.rs", "include!(env!(\"EXTRA_SOURCE\"));\n"),
            ("data/extra.rs", "pub fn extra() {}\n"),
        ],
        "data/extra.rs",
        "src/inc.rs",
    );
}

const WORKSPACE: (&str, &str) = ("Cargo.toml", "[workspace]\nmembers = [\"app\"]\n");

const APP_MANIFEST: (&str, &str) = (
    "app/Cargo.toml",
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);

const APP_LIB: (&str, &str) = ("app/src/lib.rs", "pub mod inc;\npub mod other;\n");

const APP_OTHER: (&str, &str) = ("app/src/other.rs", "pub fn other() -> u32 {\n    1\n}\n");

const OUTSIDE: (&str, &str) = ("shared/x.txt", "one\n");

fn assert_outside_file_selects(includer: &str) {
    assert_selects(
        &[
            WORKSPACE,
            APP_MANIFEST,
            APP_LIB,
            APP_OTHER,
            ("app/src/inc.rs", includer),
            OUTSIDE,
        ],
        "shared/x.txt",
        "app/src/inc.rs",
    );
}

#[test]
fn an_include_str_with_an_env_variable_selects_the_including_file_on_a_change_outside_the_package()
{
    assert_outside_file_selects(
        "pub const TEXT: &str = include_str!(concat!(env!(\"SOME_DIR\"), \"/x.txt\"));\n",
    );
}

#[test]
fn an_include_str_with_option_env_selects_the_including_file_on_a_change_outside_the_package() {
    assert_outside_file_selects(
        "pub const TEXT: &str = include_str!(concat!(option_env!(\"SOME_DIR\").unwrap(), \"/x.txt\"));\n",
    );
}

#[test]
fn an_include_str_with_a_custom_macro_selects_the_including_file_on_a_change_outside_the_package() {
    assert_outside_file_selects(
        "macro_rules! target {\n    () => {\n        \"../../shared/x.txt\"\n    };\n}\npub const TEXT: &str = include_str!(target!());\n",
    );
}

#[test]
fn an_include_bytes_with_an_env_variable_selects_the_including_file_on_a_change_outside_the_package(
) {
    assert_outside_file_selects(
        "pub const BYTES: &[u8] = include_bytes!(concat!(env!(\"SOME_DIR\"), \"/x.txt\"));\n",
    );
}

#[test]
fn an_include_with_out_dir_and_another_unresolved_part_does_not_select_on_a_change_of_a_data_file()
{
    assert_does_not_select(
        &[
            WORKSPACE,
            APP_MANIFEST,
            APP_LIB,
            APP_OTHER,
            (
                "app/src/inc.rs",
                "include!(concat!(env!(\"OUT_DIR\"), \"/\", env!(\"GENERATED\")));\n",
            ),
            ("app/build.rs", "fn main() {}\n"),
            ("app/data.txt", "one\n"),
        ],
        "app/data.txt",
        "app/src/inc.rs",
    );
}

#[test]
fn an_include_with_option_env_of_out_dir_selects_the_including_file_on_a_change_of_the_build_script(
) {
    assert_selects(
        &[
            WORKSPACE,
            APP_MANIFEST,
            APP_LIB,
            APP_OTHER,
            (
                "app/src/inc.rs",
                "include!(concat!(option_env!(\"OUT_DIR\").unwrap(), \"/gen.rs\"));\n",
            ),
            ("app/build.rs", "fn main() {}\n"),
        ],
        "app/build.rs",
        "app/src/inc.rs",
    );
}

#[test]
fn a_file_that_no_include_names_does_not_select_the_including_file() {
    assert_does_not_select(
        &[
            MANIFEST,
            LIB,
            OTHER,
            ("src/inc.rs", "include!(\"../shared.rs\");\n"),
            ("shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
            ("unrelated.rs", "pub fn unrelated() {}\n"),
        ],
        "unrelated.rs",
        "src/inc.rs",
    );
}

#[test]
fn an_include_of_a_missing_file_adds_no_edge_and_does_not_fail() {
    assert_does_not_select(
        &[
            MANIFEST,
            LIB,
            OTHER,
            ("src/inc.rs", "include!(\"../missing.rs\");\n"),
            ("shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
        ],
        "shared.rs",
        "src/inc.rs",
    );
}

const README: (&str, &str) = ("README.md", "one\n");
const DATA: (&str, &str) = ("data/x.txt", "one\n");

fn assert_include_selects(includer: &str, target: (&str, &str)) {
    assert_selects(
        &[MANIFEST, LIB, OTHER, ("src/inc.rs", includer), target],
        target.0,
        "src/inc.rs",
    );
}

#[test]
fn an_include_in_an_inner_doc_attribute_selects_the_including_file() {
    assert_include_selects("#![doc = include_str!(\"../README.md\")]\n", README);
}

#[test]
fn an_include_in_a_cfg_attr_attribute_selects_the_including_file() {
    assert_include_selects(
        "#[cfg_attr(docsrs, doc = include_str!(\"../README.md\"))]\npub struct A;\n",
        README,
    );
}

#[test]
fn an_include_in_the_arguments_of_another_macro_selects_the_including_file() {
    assert_include_selects(
        "#[test]\nfn t() {\n    assert_eq!(include_str!(\"../data/x.txt\"), \"one\\n\");\n}\n",
        DATA,
    );
}

#[test]
fn an_include_named_by_a_std_path_selects_the_including_file() {
    assert_include_selects(
        "pub const A: &str = ::std::include_str!(\"../data/x.txt\");\n",
        DATA,
    );
}

#[test]
fn an_include_with_braces_selects_the_including_file() {
    assert_include_selects(
        "pub const A: &str = include_str! { \"../data/x.txt\" };\n",
        DATA,
    );
}

#[test]
fn an_included_file_that_includes_a_file_selects_the_first_including_file() {
    assert_selects(
        &[
            MANIFEST,
            LIB,
            OTHER,
            ("src/inc.rs", "include!(\"../gen/inner.rs\");\n"),
            (
                "gen/inner.rs",
                "pub const A: &str = include_str!(\"../data/x.txt\");\n",
            ),
            DATA,
        ],
        DATA.0,
        "src/inc.rs",
    );
}

#[test]
fn an_include_with_a_macro_parameter_selects_the_file_that_passes_the_path() {
    assert_selects(
        &[
            MANIFEST,
            (
                "src/lib.rs",
                "#[macro_use]\npub mod mac;\npub mod inc;\npub mod other;\n",
            ),
            OTHER,
            (
                "src/mac.rs",
                "macro_rules! read {\n    ($p:literal) => {\n        include_str!($p)\n    };\n}\n",
            ),
            (
                "src/inc.rs",
                "pub const A: &str = read!(\"../data/x.txt\");\n",
            ),
            DATA,
        ],
        DATA.0,
        "src/inc.rs",
    );
}
