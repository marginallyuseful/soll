use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const COREX_LIB: &str = "mod inner;\n\npub use inner::INNER;\n\npub const MODE: &str = \"a\";\n\npub fn value() -> u32 {\n    1\n}\n\npub struct Thing(pub u8);\n";
const COREX_INNER: &str = "pub const INNER: u32 = 1;\n";
const OTHER_LIB: &str = "pub fn other() -> u32 {\n    7\n}\n";
const TOP_LIB: &str = "crates/top/src/lib.rs";
const TOP_IT: &str = "crates/top/tests/it.rs";
const OTHER: &str = "crates/other/src/lib.rs";
const COREX_CHANGE: &str = "crates/corex/src/lib.rs";

fn manifest(name: &str, dependency: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{dependency}\n"
    )
}

fn top_lib(body: &str) -> String {
    format!("{body}\n\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn unit_check() {{}}\n}}\n")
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

fn repository(top_manifest: &str, files: &[(&str, String)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    let mut all: Vec<(String, String)> = vec![
        (
            "Cargo.toml".into(),
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n".into(),
        ),
        ("crates/corex/Cargo.toml".into(), manifest("corex", "")),
        ("crates/corex/src/lib.rs".into(), COREX_LIB.into()),
        ("crates/corex/src/inner.rs".into(), COREX_INNER.into()),
        ("crates/other/Cargo.toml".into(), manifest("other", "")),
        (OTHER.into(), OTHER_LIB.into()),
        ("crates/top/Cargo.toml".into(), top_manifest.into()),
    ];
    all.extend(
        files
            .iter()
            .map(|(path, text)| (path.to_string(), text.clone())),
    );
    for (path, content) in all {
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

fn corex_dependency() -> String {
    manifest("top", "corex = { path = \"../corex\" }")
}

fn assert_selects_top(
    top_manifest: &str,
    files: &[(&str, String)],
    changed: &str,
    expected: &[&str],
) {
    let repo = repository(top_manifest, files);
    let selected = selection(repo.path(), changed);
    for path in expected {
        assert!(
            selected.contains(*path),
            "a change of {changed} must select {path}, got {selected:?}"
        );
    }
    assert!(
        !selected.contains(OTHER),
        "a change of {changed} must not select {OTHER}, got {selected:?}"
    );
}

fn with_it(body: &str) -> Vec<(&'static str, String)> {
    vec![
        (TOP_LIB, top_lib(body)),
        (
            TOP_IT,
            "use top::mode;\n\n#[test]\nfn calls_top() {\n    let _ = mode();\n}\n".into(),
        ),
    ]
}

#[test]
fn an_expression_path_selects_the_dependent() {
    let files = with_it("pub fn mode() -> &'static str {\n    corex::MODE\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_with_a_leading_double_colon_selects_the_dependent() {
    let files = with_it("pub fn mode() -> u32 {\n    ::corex::value()\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_in_a_type_position_selects_the_dependent() {
    let files = with_it("pub fn mode() -> usize {\n    std::mem::size_of::<corex::Thing>()\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_renamed_dependency_selects_the_dependent() {
    let files = with_it("pub fn mode() -> &'static str {\n    cx::MODE\n}");
    let renamed = manifest("top", "cx = { package = \"corex\", path = \"../corex\" }");
    assert_selects_top(&renamed, &files, COREX_CHANGE, &[TOP_LIB, TOP_IT]);
}

#[test]
fn an_integration_test_with_a_qualified_path_is_selected() {
    let files = vec![
        (TOP_LIB, top_lib("pub fn own() -> u32 {\n    5\n}")),
        (
            TOP_IT,
            "#[test]\nfn mode_is_a() {\n    assert_eq!(corex::MODE, \"a\");\n}\n".into(),
        ),
    ];
    assert_selects_top(&corex_dependency(), &files, COREX_CHANGE, &[TOP_IT]);
}

#[test]
fn a_change_of_a_reexported_submodule_selects_the_dependent() {
    let files = with_it("pub fn mode() -> u32 {\n    corex::INNER\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        "crates/corex/src/inner.rs",
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_inside_a_macro_selects_the_dependent() {
    let files = with_it("pub fn mode() -> String {\n    format!(\"{}\", corex::MODE)\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_use_inside_a_function_selects_the_dependent() {
    let files = with_it("pub fn mode() -> &'static str {\n    use corex::MODE;\n    MODE\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_hyphenated_package_name_selects_the_dependent() {
    let files = with_it("pub fn mode() -> &'static str {\n    corex_lib::MODE\n}");
    let hyphenated = manifest("top", "corex-lib = { path = \"../corex\" }");
    assert_selects_top(&hyphenated, &files, COREX_CHANGE, &[TOP_LIB, TOP_IT]);
}

#[test]
fn a_top_level_use_still_selects_the_dependent() {
    let files = with_it("use corex::MODE;\n\npub fn mode() -> &'static str {\n    MODE\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_to_the_standard_library_adds_no_edge_to_a_workspace_crate() {
    let files = with_it("pub fn size() -> usize {\n    std::mem::size_of::<u8>()\n}");
    let repo = repository(&corex_dependency(), &files);
    let selected = selection(repo.path(), COREX_CHANGE);
    assert!(
        !selected.contains(TOP_LIB) && !selected.contains(TOP_IT),
        "a path into std must not select the dependent, got {selected:?}"
    );
}

#[test]
fn a_change_of_an_unrelated_crate_does_not_select_the_dependent() {
    let files = with_it("pub fn mode() -> &'static str {\n    corex::MODE\n}");
    let repo = repository(&corex_dependency(), &files);
    let selected = selection(repo.path(), OTHER);
    assert!(
        !selected.contains(TOP_LIB) && !selected.contains(TOP_IT),
        "a change of other must not select top, got {selected:?}"
    );
}

#[test]
fn every_selection_of_the_base_layouts_stays_selected() {
    let layouts: [(&str, &str, &str, &[&str]); 4] = [
        (
            "use corex::MODE;\n\npub fn mode() -> &'static str {\n    MODE\n}",
            "corex = { path = \"../corex\" }",
            COREX_CHANGE,
            &[TOP_LIB, TOP_IT],
        ),
        (
            "use corex::{MODE, value};\n\npub fn mode() -> (&'static str, u32) {\n    (MODE, value())\n}",
            "corex = { path = \"../corex\" }",
            COREX_CHANGE,
            &[TOP_LIB, TOP_IT],
        ),
        (
            "use cx::MODE;\n\npub fn mode() -> &'static str {\n    MODE\n}",
            "cx = { package = \"corex\", path = \"../corex\" }",
            COREX_CHANGE,
            &[TOP_LIB, TOP_IT],
        ),
        (
            "pub fn mode() -> &'static str {\n    \"a\"\n}",
            "corex = { path = \"../corex\" }",
            "crates/top/src/lib.rs",
            &[TOP_LIB, TOP_IT],
        ),
    ];
    for (body, dependency, changed, expected) in layouts {
        let files = with_it(body);
        assert_selects_top(&manifest("top", dependency), &files, changed, expected);
    }
}

#[test]
fn a_path_of_a_macro_call_selects_the_dependent() {
    let files = with_it("pub fn mode() -> u32 {\n    corex::value_of!()\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_in_a_derive_attribute_selects_the_dependent() {
    let files = with_it("#[derive(corex::Marker)]\npub struct A;\npub fn mode() {}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_of_an_attribute_selects_the_dependent() {
    let files = with_it("#[corex::wrap]\npub fn mode() {}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_in_a_match_pattern_selects_the_dependent() {
    let files = with_it("pub fn mode() -> bool {\n    matches!(1, corex::ONE)\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_of_a_struct_expression_selects_the_dependent() {
    let files = with_it("pub fn mode() {\n    let _ = corex::Thing {};\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_of_a_qualified_trait_selects_the_dependent() {
    let files = with_it("pub fn mode() -> u8 {\n    <u8 as corex::Named>::NAME\n}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_path_of_an_impl_header_selects_the_dependent() {
    let files = with_it("pub struct A;\nimpl corex::Named for A {}\npub fn mode() {}");
    assert_selects_top(
        &corex_dependency(),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

const ROOT_WITH_WORKSPACE_DEPENDENCY: (&str, &str) = (
    "Cargo.toml",
    "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\ncorex = { path = \"crates/corex\" }\n",
);

fn assert_workspace_dependency_selects_top(body: &str) {
    let mut files = with_it(body);
    files.push((
        ROOT_WITH_WORKSPACE_DEPENDENCY.0,
        ROOT_WITH_WORKSPACE_DEPENDENCY.1.into(),
    ));
    assert_selects_top(
        &manifest("top", "corex = { workspace = true }"),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_use_of_a_workspace_dependency_selects_the_dependent() {
    assert_workspace_dependency_selects_top(
        "use corex::MODE;\npub fn mode() -> &'static str {\n    MODE\n}",
    );
}

#[test]
fn a_qualified_path_to_a_workspace_dependency_selects_the_dependent() {
    assert_workspace_dependency_selects_top("pub fn mode() -> &'static str {\n    corex::MODE\n}");
}

fn renamed_workspace_root(entry: &str) -> (&'static str, String) {
    (
        "Cargo.toml",
        format!(
            "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n\n[workspace.dependencies]\n{entry}\n"
        ),
    )
}

fn renamed_workspace_files(body: &str, entry: &str) -> Vec<(&'static str, String)> {
    let mut files = with_it(body);
    files.push(renamed_workspace_root(entry));
    files
}

const RENAMED_WITH_PATH: &str = "cx = { package = \"corex\", path = \"crates/corex\" }";

#[test]
fn a_use_of_a_renamed_workspace_dependency_selects_the_dependent() {
    let files = renamed_workspace_files(
        "use cx::MODE;\npub fn mode() -> &'static str {\n    MODE\n}",
        RENAMED_WITH_PATH,
    );
    assert_selects_top(
        &manifest("top", "cx = { workspace = true }"),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_qualified_path_to_a_renamed_workspace_dependency_selects_the_dependent() {
    let files = renamed_workspace_files(
        "pub fn mode() -> &'static str {\n    cx::MODE\n}",
        RENAMED_WITH_PATH,
    );
    assert_selects_top(
        &manifest("top", "cx = { workspace = true }"),
        &files,
        COREX_CHANGE,
        &[TOP_LIB, TOP_IT],
    );
}

#[test]
fn a_renamed_workspace_dev_dependency_selects_the_integration_test() {
    let mut files = vec![
        (TOP_LIB, top_lib("pub fn own() -> u32 {\n    5\n}")),
        (
            TOP_IT,
            "#[test]\nfn mode_is_a() {\n    assert_eq!(cx::MODE, \"a\");\n}\n".into(),
        ),
    ];
    files.push(renamed_workspace_root(RENAMED_WITH_PATH));
    let top = "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dev-dependencies]\ncx = { workspace = true }\n";
    assert_selects_top(top, &files, COREX_CHANGE, &[TOP_IT]);
}

#[test]
fn a_renamed_workspace_dependency_from_a_registry_does_not_select_the_dependent() {
    let files = renamed_workspace_files(
        "pub fn mode() -> &'static str {\n    cx::MODE\n}",
        "cx = { package = \"corex\", version = \"1\" }",
    );
    let repo = repository(&manifest("top", "cx = { workspace = true }"), &files);
    let selected = selection(repo.path(), COREX_CHANGE);
    assert!(
        !selected.contains(TOP_LIB) && !selected.contains(TOP_IT),
        "a registry dependency must not select top on a change of the workspace crate, got {selected:?}"
    );
}
