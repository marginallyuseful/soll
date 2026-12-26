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
fn a_file_read_with_a_renamed_include_str_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            (
                "src/lib.rs",
                "use std::include_str as embed;\npub const T: &str = embed!(\"data.txt\");\n",
            ),
            ("src/data.txt", "one\n"),
        ],
        "src/data.txt",
        "src/lib.rs",
    );
}

#[test]
fn a_file_read_with_a_renamed_include_bytes_in_a_use_group_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            (
                "src/lib.rs",
                "use core::{include_bytes as raw, include_str};\npub const T: &[u8] = raw!(\"data.txt\");\n",
            ),
            ("src/data.txt", "one\n"),
        ],
        "src/data.txt",
        "src/lib.rs",
    );
}

#[test]
fn a_local_macro_with_the_name_of_a_renamed_include_does_not_select_the_file() {
    assert_does_not_select(
        &[
            MANIFEST,
            (
                "src/lib.rs",
                "macro_rules! embed {\n    ($x:literal) => {\n        $x\n    };\n}\npub const T: &str = embed!(\"data.txt\");\n",
            ),
            ("src/data.txt", "one\n"),
        ],
        "src/data.txt",
        "src/lib.rs",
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

const NON_RUST_BODY_FIXTURE: [(&str, &str); 6] = [
    MANIFEST,
    ("src/lib.rs", "include!(\"body.inc\");\npub mod other;\n"),
    OTHER,
    (
        "src/body.inc",
        "pub const T: &str = include_str!(\"data.txt\");\n",
    ),
    ("src/data.txt", "one\n"),
    ("src/other.txt", "two\n"),
];

#[test]
fn an_include_str_in_an_included_non_rust_body_selects_the_including_file() {
    assert_selects(&NON_RUST_BODY_FIXTURE, "src/data.txt", "src/lib.rs");
}

#[test]
fn an_include_str_in_an_included_non_rust_body_selects_the_body() {
    assert_selects(&NON_RUST_BODY_FIXTURE, "src/data.txt", "src/body.inc");
}

#[test]
fn a_file_that_an_included_non_rust_body_does_not_name_does_not_select_the_including_file() {
    assert_does_not_select(&NON_RUST_BODY_FIXTURE, "src/other.txt", "src/lib.rs");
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
                "macro_rules! text {\n    () => {\n        include_str!(\"../text.txt\")\n    };\n}\npub fn text() -> &'static str {\n    text!()\n}\n",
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

const OUT_DIR_INCLUDER: (&str, &str) = (
    "src/inc.rs",
    "include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\"));\n",
);

const SCRIPT: &str = "fn main() {}\n";

fn manifest_with(extra: &str) -> String {
    format!("{}{extra}", MANIFEST.1)
}

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn selection_since_parent(root: &Path) -> Vec<BTreeSet<String>> {
    [&[][..], &["--no-cache"][..]]
        .iter()
        .map(|extra| {
            let output = Command::new(env!("CARGO_BIN_EXE_soll"))
                .args(["affected", "--task", "test", "--base", "HEAD~1"])
                .args(*extra)
                .current_dir(root)
                .output()
                .expect("spawn soll binary");
            let stdout = String::from_utf8_lossy(&output.stdout);
            let envelope: serde_json::Value =
                serde_json::from_str(&stdout).unwrap_or_else(|error| {
                    panic!("soll output was not valid JSON: {error}\n{stdout}")
                });
            envelope["data"]["files"]
                .as_array()
                .expect("files must be an array")
                .iter()
                .map(|file| file["path"].as_str().expect("path").to_string())
                .collect()
        })
        .collect()
}

fn commit_all(root: &Path) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "-m", "change"]);
}

fn build_script_fixture(manifest: &str, scripts: &[&str]) -> TempDir {
    let mut files = vec![("Cargo.toml", manifest), LIB, OTHER, OUT_DIR_INCLUDER];
    files.extend(scripts.iter().map(|path| (*path, SCRIPT)));
    repository(&files)
}

fn assert_change_selects_includer(repo: &TempDir, selected: bool) {
    for found in selection_since_parent(repo.path()) {
        assert_eq!(
            found.contains(OUT_DIR_INCLUDER.0),
            selected,
            "selection of {} must be {selected}, selected: {found:?}",
            OUT_DIR_INCLUDER.0
        );
    }
}

#[test]
fn a_deleted_build_script_selects_the_file_that_includes_the_out_dir() {
    let repo = build_script_fixture(MANIFEST.1, &["build.rs"]);
    git(repo.path(), &["rm", "-q", "build.rs"]);
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_deleted_build_script_that_the_manifest_names_selects_the_file_that_includes_the_out_dir() {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/gen.rs\"\n"),
        &["tools/gen.rs"],
    );
    git(repo.path(), &["rm", "-q", "tools/gen.rs"]);
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_renamed_build_script_that_the_manifest_names_selects_the_file_that_includes_the_out_dir() {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/gen.rs\"\n"),
        &["tools/gen.rs"],
    );
    git(repo.path(), &["mv", "tools/gen.rs", "tools/codegen.rs"]);
    write(
        repo.path(),
        "Cargo.toml",
        &manifest_with("build = \"tools/codegen.rs\"\n"),
    );
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_build_script_renamed_to_a_path_that_the_manifest_names_selects_the_file_that_includes_the_out_dir(
) {
    let repo = build_script_fixture(MANIFEST.1, &["build.rs"]);
    std::fs::create_dir_all(repo.path().join("tools")).unwrap();
    git(repo.path(), &["mv", "build.rs", "tools/gen.rs"]);
    write(
        repo.path(),
        "Cargo.toml",
        &manifest_with("build = \"tools/gen.rs\"\n"),
    );
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_build_script_deleted_with_its_manifest_entry_selects_the_file_that_includes_the_out_dir() {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/gen.rs\"\n"),
        &["tools/gen.rs"],
    );
    git(repo.path(), &["rm", "-q", "tools/gen.rs"]);
    write(repo.path(), "Cargo.toml", MANIFEST.1);
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_build_script_deleted_and_turned_off_in_the_manifest_selects_the_file_that_includes_the_out_dir(
) {
    let repo = build_script_fixture(MANIFEST.1, &["build.rs"]);
    git(repo.path(), &["rm", "-q", "build.rs"]);
    write(repo.path(), "Cargo.toml", &manifest_with("build = false\n"));
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_manifest_that_names_another_build_script_selects_the_file_that_includes_the_out_dir() {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/a.rs\"\n"),
        &["tools/a.rs", "tools/b.rs"],
    );
    write(
        repo.path(),
        "Cargo.toml",
        &manifest_with("build = \"tools/b.rs\"\n"),
    );
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_change_of_a_build_rs_that_the_manifest_does_not_name_selects_the_out_dir_includer_with_its_package(
) {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/gen.rs\"\n"),
        &["tools/gen.rs", "build.rs"],
    );
    write(repo.path(), "build.rs", "fn main() {\n    println!();\n}\n");
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_deleted_build_rs_that_the_manifest_does_not_name_selects_the_out_dir_includer_with_its_package(
) {
    let repo = build_script_fixture(
        &manifest_with("build = \"tools/gen.rs\"\n"),
        &["tools/gen.rs", "build.rs"],
    );
    git(repo.path(), &["rm", "-q", "build.rs"]);
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_manifest_change_selects_a_file_that_includes_no_out_dir_path_with_its_package() {
    let repo = repository(&[
        MANIFEST,
        LIB,
        OTHER,
        ("src/inc.rs", "include!(\"../gen/inner.rs\");\n"),
        ("gen/inner.rs", "pub fn inner() {}\n"),
        ("build.rs", SCRIPT),
    ]);
    write(repo.path(), "Cargo.toml", &manifest_with("build = false\n"));
    commit_all(repo.path());
    assert_change_selects_includer(&repo, true);
}

#[test]
fn a_manifest_change_of_another_package_does_not_select_the_out_dir_includer() {
    let other_manifest = "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let repo = repository(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"tool\"]\n"),
        APP_MANIFEST,
        APP_LIB,
        APP_OTHER,
        ("app/src/inc.rs", OUT_DIR_INCLUDER.1),
        ("app/build.rs", SCRIPT),
        ("tool/Cargo.toml", other_manifest),
        ("tool/src/lib.rs", "pub fn tool() {}\n"),
        ("tool/build.rs", SCRIPT),
    ]);
    write(
        repo.path(),
        "tool/Cargo.toml",
        &format!("{other_manifest}build = false\n"),
    );
    git(repo.path(), &["rm", "-q", "tool/build.rs"]);
    commit_all(repo.path());
    for found in selection_since_parent(repo.path()) {
        assert!(
            !found.contains("app/src/inc.rs"),
            "a change of tool/Cargo.toml must not select app/src/inc.rs, selected: {found:?}"
        );
    }
}

fn edges_of(root: &Path, file: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", file])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll output was not valid JSON: {error}\n{stdout}"));
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| edge["to"].as_str().expect("to").to_string())
        .collect()
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_string()).collect()
}

const MODULE_DATA: (&str, &str) = ("src/data.rs", "pub fn data() {}\n");
const FILE_DATA: (&str, &str) = ("src/data", "one\n");

#[test]
fn a_module_named_like_the_include_path_keeps_both_edges() {
    let repo = repository(&[
        MANIFEST,
        (
            "src/lib.rs",
            "pub mod data;\npub mod other;\npub const T: &str = include_str!(\"data\");\n",
        ),
        OTHER,
        MODULE_DATA,
        FILE_DATA,
    ]);
    assert_eq!(
        edges_of(repo.path(), "src/lib.rs"),
        set(&["src/data", "src/data.rs", "src/other.rs"])
    );
    for changed in [FILE_DATA.0, MODULE_DATA.0] {
        assert!(
            selection(repo.path(), changed).contains("src/lib.rs"),
            "change of {changed} must select src/lib.rs"
        );
    }
}

#[test]
fn a_module_named_like_a_file_with_no_include_adds_no_edge_to_that_file() {
    let repo = repository(&[
        MANIFEST,
        ("src/lib.rs", "pub mod data;\npub mod other;\n"),
        OTHER,
        MODULE_DATA,
        FILE_DATA,
    ]);
    assert_eq!(
        edges_of(repo.path(), "src/lib.rs"),
        set(&["src/data.rs", "src/other.rs"])
    );
    assert!(!selection(repo.path(), FILE_DATA.0).contains("src/lib.rs"));
}

#[test]
fn an_include_named_like_a_module_with_no_module_file_adds_only_the_include_edge() {
    let repo = repository(&[
        MANIFEST,
        (
            "src/lib.rs",
            "pub mod other;\npub const T: &str = include_str!(\"data\");\n",
        ),
        OTHER,
        MODULE_DATA,
        FILE_DATA,
    ]);
    assert_eq!(
        edges_of(repo.path(), "src/lib.rs"),
        set(&["src/data", "src/other.rs"])
    );
    assert!(!selection(repo.path(), MODULE_DATA.0).contains("src/lib.rs"));
}

const MACRO_LIB: (&str, &str) = (
    "src/lib.rs",
    "#[macro_use]\nmod mac;\npub mod sub;\npub mod other;\n",
);

const MACRO_DEFINITION: (&str, &str) = (
    "src/mac.rs",
    "macro_rules! text {\n    () => {\n        include_str!(\"data.txt\")\n    };\n}\n",
);

const MACRO_SUB: (&str, &str) = ("src/sub/mod.rs", "pub mod user;\n");

const MACRO_USER: (&str, &str) = (
    "src/sub/user.rs",
    "pub fn text() -> &'static str {\n    text!()\n}\n",
);

fn macro_fixture() -> Vec<(&'static str, &'static str)> {
    vec![
        MANIFEST,
        MACRO_LIB,
        OTHER,
        MACRO_DEFINITION,
        MACRO_SUB,
        MACRO_USER,
        ("src/sub/data.txt", "one\n"),
        ("src/data.txt", "decoy\n"),
    ]
}

#[test]
fn a_relative_include_in_a_macro_rules_body_selects_the_invoking_file_in_another_folder() {
    assert_selects(&macro_fixture(), "src/sub/data.txt", MACRO_USER.0);
}

#[test]
fn a_relative_include_in_a_macro_rules_body_does_not_resolve_from_the_defining_file() {
    assert_does_not_select(&macro_fixture(), "src/data.txt", MACRO_USER.0);
}

#[test]
fn a_file_that_does_not_invoke_the_macro_is_not_selected_by_its_include() {
    assert_does_not_select(&macro_fixture(), "src/sub/data.txt", OTHER.0);
}

#[test]
fn an_include_with_a_macro_parameter_does_not_select_a_file_that_invokes_another_macro() {
    assert_does_not_select(
        &[
            MANIFEST,
            (
                "src/lib.rs",
                "#[macro_use]\npub mod mac;\npub mod inc;\npub mod other;\n",
            ),
            OTHER,
            (
                "src/mac.rs",
                "macro_rules! read {\n    ($p:literal) => {\n        include_str!($p)\n    };\n}\nmacro_rules! plain {\n    () => {\n        1\n    };\n}\n",
            ),
            ("src/inc.rs", "pub const A: u32 = plain!();\n"),
            DATA,
        ],
        DATA.0,
        "src/inc.rs",
    );
}

const TOP_LEVEL_INCLUDE_LIB: (&str, &str) = (
    "src/lib.rs",
    "include!(\"gen.rs\");\npub mod other;\npub fn lib() -> u32 {\n    gen()\n}\n",
);

const TOP_LEVEL_INCLUDED: (&str, &str) = ("src/gen.rs", "pub fn gen() -> u32 {\n    1\n}\n");

fn top_level_include_fixture() -> Vec<(&'static str, &'static str)> {
    vec![MANIFEST, TOP_LEVEL_INCLUDE_LIB, TOP_LEVEL_INCLUDED, OTHER]
}

fn affected_envelope(root: &Path, extra: &[&str]) -> (i32, serde_json::Value) {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", TOP_LEVEL_INCLUDED.0])
        .args(extra)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll output was not valid JSON: {error}\n{stdout}"));
    (output.status.code().expect("exit code"), envelope)
}

fn selected_paths(envelope: &serde_json::Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn reported_diagnostics(envelope: &serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    (
        envelope.get("errors").cloned().unwrap_or_default(),
        envelope.get("warnings").cloned().unwrap_or_default(),
    )
}

#[test]
fn a_top_level_include_passes_strict_and_selects_the_including_file() {
    let repo = repository(&top_level_include_fixture());
    let (code, envelope) = affected_envelope(repo.path(), &["--strict", "--no-cache"]);
    assert_eq!(code, 0, "strict run must exit 0: {envelope}");
    assert_eq!(
        envelope["errors"],
        serde_json::json!([]),
        "a top-level include must not report an error"
    );
    assert!(
        selected_paths(&envelope).contains(TOP_LEVEL_INCLUDE_LIB.0),
        "change of {} must select {}: {envelope}",
        TOP_LEVEL_INCLUDED.0,
        TOP_LEVEL_INCLUDE_LIB.0
    );
}

#[test]
fn a_top_level_include_passes_strict_with_a_warm_cache() {
    let repo = repository(&top_level_include_fixture());
    let (cold_code, cold) = affected_envelope(repo.path(), &["--strict"]);
    let (warm_code, warm) = affected_envelope(repo.path(), &["--strict"]);
    assert_eq!(cold_code, 0, "cold strict run must exit 0: {cold}");
    assert_eq!(warm_code, 0, "warm strict run must exit 0: {warm}");
    assert!(selected_paths(&warm).contains(TOP_LEVEL_INCLUDE_LIB.0));
}

#[test]
fn a_top_level_include_reports_the_same_diagnostics_cold_warm_and_without_cache() {
    let repo = repository(&top_level_include_fixture());
    let (_, cold) = affected_envelope(repo.path(), &[]);
    std::fs::write(
        repo.path().join(OTHER.0),
        "pub fn other() -> u32 {\n    2\n}\n",
    )
    .unwrap();
    let (_, warm) = affected_envelope(repo.path(), &[]);
    let (_, uncached) = affected_envelope(repo.path(), &["--no-cache"]);
    assert_eq!(
        reported_diagnostics(&cold),
        reported_diagnostics(&warm),
        "cold and warm runs must report the same diagnostics"
    );
    assert_eq!(
        reported_diagnostics(&warm),
        reported_diagnostics(&uncached),
        "warm and uncached runs must report the same diagnostics"
    );
}

#[test]
fn a_top_level_include_does_not_select_an_unrelated_module() {
    let repo = repository(&top_level_include_fixture());
    let (_, envelope) = affected_envelope(repo.path(), &["--no-cache"]);
    assert!(
        !selected_paths(&envelope).contains(OTHER.0),
        "change of {} must not select {}: {envelope}",
        TOP_LEVEL_INCLUDED.0,
        OTHER.0
    );
}

fn linked_repository(files: &[(&str, &str)], links: &[(&str, &str)]) -> TempDir {
    let dir = repository(files);
    let root = dir.path();
    for (link, target) in links {
        let full = root.join(link);
        std::fs::create_dir_all(full.parent().expect("link path has a parent")).unwrap();
        std::os::unix::fs::symlink(target, full).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "links"]);
    dir
}

const LINKED_FILE_FIXTURE: [(&str, &str); 5] = [
    MANIFEST,
    (
        "src/lib.rs",
        "pub const T: &str = include_str!(\"link.txt\");\npub mod other;\n",
    ),
    OTHER,
    ("real/data.txt", "one\n"),
    ("real/other.txt", "two\n"),
];

const LINKED_FOLDER_FIXTURE: [(&str, &str); 5] = [
    MANIFEST,
    (
        "src/lib.rs",
        "pub const T: &str = include_str!(\"assets/data.txt\");\npub mod other;\n",
    ),
    OTHER,
    ("shared/data.txt", "one\n"),
    ("shared/other.txt", "two\n"),
];

fn linked_selection(
    files: &[(&str, &str)],
    links: &[(&str, &str)],
    changed: &str,
) -> BTreeSet<String> {
    let repo = linked_repository(files, links);
    selection(repo.path(), changed)
}

#[test]
fn a_change_of_the_target_of_a_linked_include_selects_the_including_file() {
    let found = linked_selection(
        &LINKED_FILE_FIXTURE,
        &[("src/link.txt", "../real/data.txt")],
        "real/data.txt",
    );
    assert!(found.contains("src/lib.rs"), "selected: {found:?}");
}

#[test]
fn a_change_of_a_file_in_a_linked_include_folder_selects_the_including_file() {
    let found = linked_selection(
        &LINKED_FOLDER_FIXTURE,
        &[("src/assets", "../shared")],
        "shared/data.txt",
    );
    assert!(found.contains("src/lib.rs"), "selected: {found:?}");
}

#[test]
fn a_change_of_a_file_next_to_a_linked_include_target_does_not_select_the_including_file() {
    let found = linked_selection(
        &LINKED_FILE_FIXTURE,
        &[("src/link.txt", "../real/data.txt")],
        "real/other.txt",
    );
    assert!(!found.contains("src/lib.rs"), "selected: {found:?}");
}

#[test]
fn a_change_of_an_unnamed_file_in_a_linked_include_folder_does_not_select_the_including_file() {
    let found = linked_selection(
        &LINKED_FOLDER_FIXTURE,
        &[("src/assets", "../shared")],
        "shared/other.txt",
    );
    assert!(!found.contains("src/lib.rs"), "selected: {found:?}");
}

const INCLUDED_MOD_FIXTURE: [(&str, &str); 6] = [
    MANIFEST,
    ("src/lib.rs", "include!(\"gen/a.rs\");\npub mod other;\n"),
    OTHER,
    ("src/gen/a.rs", "mod child;\n"),
    ("src/gen/child.rs", "pub fn f() {}\n"),
    ("src/child.rs", "pub fn f() {}\n"),
];

#[test]
fn a_module_that_an_included_file_declares_selects_the_including_file() {
    assert_selects(&INCLUDED_MOD_FIXTURE, "src/gen/child.rs", "src/lib.rs");
}

#[test]
fn a_file_next_to_the_including_file_with_the_name_of_an_included_module_does_not_select_it() {
    assert_does_not_select(&INCLUDED_MOD_FIXTURE, "src/child.rs", "src/lib.rs");
}

const NESTED_MACRO_FIXTURE: [(&str, &str); 7] = [
    MANIFEST,
    (
        "src/lib.rs",
        "macro_rules! inner {\n    () => {\n        include_str!(\"data.txt\")\n    };\n}\nmacro_rules! outer {\n    () => {\n        inner!()\n    };\n}\npub mod sub;\npub mod other;\n",
    ),
    OTHER,
    ("src/sub/mod.rs", "pub const T: &str = outer!();\n"),
    ("src/sub/data.txt", "one\n"),
    ("src/sub/other.txt", "two\n"),
    ("src/data.txt", "three\n"),
];

#[test]
fn an_include_in_a_macro_that_another_macro_calls_selects_the_invoker() {
    assert_selects(&NESTED_MACRO_FIXTURE, "src/sub/data.txt", "src/sub/mod.rs");
}

#[test]
fn a_file_that_a_nested_macro_include_does_not_name_does_not_select_the_invoker() {
    assert_does_not_select(&NESTED_MACRO_FIXTURE, "src/sub/other.txt", "src/sub/mod.rs");
}

const WRAPPED_MACRO_FIXTURE: [(&str, &str); 7] = [
    MANIFEST,
    (
        "src/lib.rs",
        "macro_rules! wrap {\n    ($($t:tt)*) => {\n        $($t)*\n    };\n}\nwrap! {\n    macro_rules! m {\n        () => {\n            include_str!(\"data.txt\")\n        };\n    }\n}\npub mod sub;\npub mod other;\n",
    ),
    OTHER,
    ("src/sub/mod.rs", "pub const T: &str = m!();\n"),
    ("src/sub/data.txt", "one\n"),
    ("src/sub/other.txt", "two\n"),
    ("src/data.txt", "three\n"),
];

#[test]
fn an_include_in_a_macro_defined_in_a_macro_call_selects_the_invoker_in_another_folder() {
    assert_selects(&WRAPPED_MACRO_FIXTURE, "src/sub/data.txt", "src/sub/mod.rs");
}

#[test]
fn a_file_that_a_wrapped_macro_include_does_not_name_does_not_select_the_invoker() {
    assert_does_not_select(
        &WRAPPED_MACRO_FIXTURE,
        "src/sub/other.txt",
        "src/sub/mod.rs",
    );
}

const INCLUDED_MOD_WITH_MODULE_FOLDER_FIXTURE: [(&str, &str); 7] = [
    MANIFEST,
    ("src/lib.rs", "include!(\"gen/a.rs\");\npub mod other;\n"),
    OTHER,
    ("src/gen/a.rs", "mod child;\n"),
    ("src/gen/child.rs", "pub fn f() {}\n"),
    ("src/gen/a/child.rs", "pub fn f() {}\n"),
    ("src/unrelated.rs", "pub fn f() {}\n"),
];

#[test]
fn a_module_that_an_included_file_declares_selects_the_including_file_when_a_module_folder_also_has_it(
) {
    assert_selects(
        &INCLUDED_MOD_WITH_MODULE_FOLDER_FIXTURE,
        "src/gen/child.rs",
        "src/lib.rs",
    );
}

#[test]
fn a_module_in_the_module_folder_of_an_included_file_still_selects_the_including_file() {
    assert_selects(
        &INCLUDED_MOD_WITH_MODULE_FOLDER_FIXTURE,
        "src/gen/a/child.rs",
        "src/lib.rs",
    );
}

const NESTED_INCLUDED_MOD_WITH_MODULE_FOLDER_FIXTURE: [(&str, &str); 8] = [
    MANIFEST,
    ("src/lib.rs", "pub mod m;\npub mod other;\n"),
    OTHER,
    ("src/m.rs", "include!(\"deep/gen/a.rs\");\n"),
    ("src/deep/gen/a.rs", "mod child;\n"),
    ("src/deep/gen/child.rs", "pub fn f() {}\n"),
    ("src/deep/gen/a/child.rs", "pub fn f() {}\n"),
    ("src/m/child.rs", "pub fn f() {}\n"),
];

#[test]
fn a_module_that_a_nested_included_file_declares_selects_the_including_module() {
    assert_selects(
        &NESTED_INCLUDED_MOD_WITH_MODULE_FOLDER_FIXTURE,
        "src/deep/gen/child.rs",
        "src/m.rs",
    );
}

const PLAIN_MODULE_FIXTURE: [(&str, &str); 6] = [
    MANIFEST,
    ("src/lib.rs", "pub mod child;\npub mod m;\npub mod other;\n"),
    OTHER,
    ("src/m.rs", "mod child;\n"),
    ("src/m/child.rs", "pub fn f() {}\n"),
    ("src/child.rs", "pub fn f() {}\n"),
];

#[test]
fn a_sibling_file_with_the_name_of_a_module_of_a_plain_module_does_not_select_it() {
    assert_does_not_select(&PLAIN_MODULE_FIXTURE, "src/child.rs", "src/m.rs");
}

const WRAP_DEFINITION: &str =
    "macro_rules! wrap {\n    ($($t:tt)*) => {\n        $($t)*\n    };\n}\n";

const WRAPPED_MANIFEST_INCLUDE: &str = "wrap! {\n    macro_rules! m {\n        () => {\n            include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/data.txt\"))\n        };\n    }\n}\n";

fn wrapped_definition(tail: &str) -> String {
    format!("{WRAP_DEFINITION}{WRAPPED_MANIFEST_INCLUDE}{tail}")
}

#[test]
fn a_wrapped_macro_include_selects_the_defining_file_when_the_macro_is_renamed_by_a_use() {
    let definition = wrapped_definition("pub(crate) use m as n;\n");
    assert_selects(
        &[
            MANIFEST,
            ("src/lib.rs", "pub mod d;\npub mod u;\npub mod other;\n"),
            OTHER,
            ("src/d.rs", &definition),
            ("src/u.rs", "use crate::d::n;\npub const T: &str = n!();\n"),
            ("data.txt", "one\n"),
        ],
        "data.txt",
        "src/d.rs",
    );
}

#[test]
fn a_wrapped_macro_include_selects_the_test_that_calls_the_macro_under_another_name() {
    let definition = wrapped_definition("");
    let definition = definition.replace(
        "wrap! {\n    macro_rules! m",
        "wrap! {\n    #[macro_export]\n    macro_rules! m",
    );
    assert_selects(
        &[
            MANIFEST,
            ("src/lib.rs", "pub mod d;\npub mod other;\n"),
            OTHER,
            ("src/d.rs", &definition),
            (
                "tests/t.rs",
                "use app::m as mm;\n#[test]\nfn t() {\n    let _ = mm!();\n}\n",
            ),
            ("data.txt", "one\n"),
        ],
        "data.txt",
        "tests/t.rs",
    );
}

#[test]
fn a_wrapped_macro_include_still_selects_the_invoker_that_calls_the_macro_by_name() {
    let definition = wrapped_definition("pub(crate) use m;\n");
    assert_selects(
        &[
            MANIFEST,
            ("src/lib.rs", "pub mod d;\npub mod u;\npub mod other;\n"),
            OTHER,
            ("src/d.rs", &definition),
            ("src/u.rs", "use crate::d::m;\npub const T: &str = m!();\n"),
            ("data.txt", "one\n"),
        ],
        "data.txt",
        "src/u.rs",
    );
}

const EXPORTED_LOAD: (&str, &str) = (
    "src/d.rs",
    "#[macro_export]\nmacro_rules! load {\n    ($k:expr) => {\n        (include_str!(\"real.txt\"), $k)\n    };\n}\n",
);

fn alias_in_another_scope_fixture(b: &str) -> [(&str, &str); 6] {
    [
        MANIFEST,
        ("src/lib.rs", "mod d;\nmod b;\n"),
        EXPORTED_LOAD,
        ("src/b.rs", b),
        ("src/real.txt", "one\n"),
        ("src/x.txt", "x\n"),
    ]
}

#[test]
fn a_call_of_a_macro_with_the_name_of_an_include_alias_in_another_module_selects_the_caller() {
    let fixture = alias_in_another_scope_fixture(
        "pub mod m {\n    use std::include_str as load;\n    pub const A: &str = load!(\"x.txt\");\n}\npub mod n {\n    use crate::load;\n    pub const B: (&str, &str) = load!(\"k\");\n}\n",
    );
    assert_selects(&fixture, "src/real.txt", "src/b.rs");
}

#[test]
fn a_call_of_a_macro_with_the_name_of_an_include_alias_in_a_function_body_selects_the_caller() {
    let fixture = alias_in_another_scope_fixture(
        "pub mod m {\n    pub fn a() -> &'static str {\n        use std::include_str as load;\n        load!(\"x.txt\")\n    }\n}\npub mod n {\n    use crate::load;\n    pub const B: (&str, &str) = load!(\"k\");\n}\n",
    );
    assert_selects(&fixture, "src/real.txt", "src/b.rs");
}

#[test]
fn a_module_with_a_cfg_attr_path_in_an_included_file_selects_the_including_file() {
    assert_selects(
        &[
            MANIFEST,
            ("src/lib.rs", "include!(\"gen/a.rs\");\npub mod other;\n"),
            OTHER,
            (
                "src/gen/a.rs",
                "#[cfg_attr(feature = \"alt\", path = \"alt.rs\")]\nmod child;\n",
            ),
            ("src/gen/child.rs", "pub fn f() {}\n"),
            ("src/gen/a/child.rs", "pub fn f() {}\n"),
            ("src/gen/alt.rs", "pub fn f() {}\n"),
        ],
        "src/gen/child.rs",
        "src/lib.rs",
    );
}
