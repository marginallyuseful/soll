use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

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

fn repo_of(files: &[(&str, &str)]) -> TempDir {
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

fn selection_of(root: &Path, args: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    value["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect()
}

fn selections(root: &Path, changed: &str) -> [(&'static str, BTreeSet<String>); 2] {
    [
        (
            "default",
            selection_of(root, &["affected", "--changed", changed]),
        ),
        (
            "test",
            selection_of(root, &["affected", "--task", "test", "--changed", changed]),
        ),
    ]
}

fn assert_selects(files: &[(&str, &str)], changed: &str, expected: &str) {
    let repo = repo_of(files);
    for (task, selected) in selections(repo.path(), changed) {
        assert!(
            selected.contains(expected),
            "task {task}: change of {changed} must select {expected}, selected: {selected:?}"
        );
    }
}

fn assert_skips(files: &[(&str, &str)], changed: &str, unexpected: &str) {
    let repo = repo_of(files);
    for (task, selected) in selections(repo.path(), changed) {
        assert!(
            !selected.contains(unexpected),
            "task {task}: change of {changed} must not select {unexpected}, selected: {selected:?}"
        );
    }
}

const ROOT_SHARED_APP: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"shared\"]\n";
const SHARED_MANIFEST: &str =
    "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const APP_MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
     [dependencies]\nshared = { path = \"../shared\" }\n";
const SHARED_LIB: &str = "pub fn value() -> i32 {\n    1\n}\n";
const MODULE_FILE: &str = "pub fn local() -> i32 {\n    2\n}\n";

fn rooted_use(app_lib: &str, with_module: bool) -> Vec<(&str, &str)> {
    let mut files = vec![
        ("Cargo.toml", ROOT_SHARED_APP),
        ("shared/Cargo.toml", SHARED_MANIFEST),
        ("shared/src/lib.rs", SHARED_LIB),
        ("app/Cargo.toml", APP_MANIFEST),
        ("app/src/lib.rs", app_lib),
    ];
    if with_module {
        files.push(("app/src/shared.rs", MODULE_FILE));
    }
    files
}

#[test]
fn rooted_plain_use_with_a_declared_module_of_the_same_name_selects_the_user_for_a_change_of_the_crate(
) {
    assert_selects(
        &rooted_use("mod shared;\nuse ::shared;\n", true),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_as_with_a_declared_module_of_the_same_name_selects_the_user_for_a_change_of_the_crate(
) {
    assert_selects(
        &rooted_use("mod shared;\nuse ::shared as ext;\n", true),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_glob_use_with_a_declared_module_of_the_same_name_selects_the_user_for_a_change_of_the_crate(
) {
    assert_selects(
        &rooted_use("mod shared;\nuse ::shared::*;\n", true),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_before_the_module_declaration_selects_the_user_for_a_change_of_the_crate() {
    assert_selects(
        &rooted_use("use ::shared::value;\nmod shared;\n", true),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_with_a_declared_module_keeps_the_edge_of_main_to_the_module_file() {
    assert_selects(
        &rooted_use("mod shared;\nuse ::shared as ext;\n", true),
        "app/src/shared.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_list_of_a_path_selects_the_user_for_a_change_of_the_crate() {
    assert_selects(
        &rooted_use("use ::{shared::value};\n", false),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_list_of_a_crate_selects_the_user_for_a_change_of_the_crate() {
    assert_selects(
        &rooted_use("use ::{shared};\n", false),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn rooted_use_list_with_a_declared_module_selects_the_user_for_a_change_of_the_crate() {
    assert_selects(
        &rooted_use("mod shared;\nuse ::{shared};\n", true),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

#[test]
fn plain_use_of_a_crate_selects_the_user_for_a_change_of_the_crate() {
    assert_selects(
        &rooted_use("use shared::value;\n", false),
        "shared/src/lib.rs",
        "app/src/lib.rs",
    );
}

fn spawning(call: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"alpha\"]\n".to_owned(),
        ),
        (
            "alpha/Cargo.toml",
            "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
             [[bin]]\nname = \"alpha\"\npath = \"src/main.rs\"\n\n\
             [[bin]]\nname = \"alpha-admin\"\npath = \"src/bin/alpha-admin.rs\"\n"
                .to_owned(),
        ),
        ("alpha/src/main.rs", "fn main() {}\n".to_owned()),
        ("alpha/src/bin/alpha-admin.rs", "fn main() {}\n".to_owned()),
        (
            "alpha/tests/spawns.rs",
            format!("#[test]\nfn spawns() {{\n    let _ = {call};\n}}\n"),
        ),
    ]
}

fn spawning_refs<'a>(files: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect()
}

#[test]
fn concat_with_a_comment_selects_the_test_for_a_change_of_the_named_binary() {
    let files = spawning("env!(concat!(\"CARGO_BIN_EXE_\", /* name */ \"alpha-admin\" // end\n))");
    assert_selects(
        &spawning_refs(&files),
        "alpha/src/bin/alpha-admin.rs",
        "alpha/tests/spawns.rs",
    );
}

#[test]
fn nested_concat_selects_the_test_for_a_change_of_the_named_binary() {
    let files = spawning("env!(concat!(concat!(\"CARGO_BIN_EXE_\", \"alpha\"), \"-admin\"))");
    assert_selects(
        &spawning_refs(&files),
        "alpha/src/bin/alpha-admin.rs",
        "alpha/tests/spawns.rs",
    );
}

const RUNS_SIBLING_BINARY: &str = "#[test]\nfn runs() {\n    \
     let admin = env!(concat!(concat!(\"CARGO_BIN_EXE_\", \"alpha\"), \"-admin\"));\n    \
     let alpha = std::path::Path::new(admin).with_file_name(\"alpha\");\n    \
     let _ = std::process::Command::new(alpha).output();\n}\n";

fn sibling_binaries(test: &str) -> Vec<(&str, &str)> {
    vec![
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", ""),
        ("src/bin/alpha.rs", "fn main() {}\n"),
        ("src/bin/alpha-admin.rs", "fn main() {}\n"),
        ("tests/control.rs", "#[test]\nfn c() {}\n"),
        ("tests/t.rs", test),
    ]
}

#[test]
fn nested_concat_keeps_the_edge_of_main_to_the_binary_named_by_the_inner_part() {
    assert_selects(
        &sibling_binaries(RUNS_SIBLING_BINARY),
        "src/bin/alpha.rs",
        "tests/t.rs",
    );
}

#[test]
fn nested_concat_selects_the_test_for_a_change_of_the_binary_named_by_the_outer_part() {
    assert_selects(
        &sibling_binaries(RUNS_SIBLING_BINARY),
        "src/bin/alpha-admin.rs",
        "tests/t.rs",
    );
}

#[test]
fn nested_concat_does_not_select_the_control_test() {
    assert_skips(
        &sibling_binaries(RUNS_SIBLING_BINARY),
        "src/bin/alpha.rs",
        "tests/control.rs",
    );
}

#[test]
fn flat_concat_selects_the_test_for_a_change_of_the_named_binary() {
    let files = spawning("env!(concat!(\"CARGO_BIN_EXE_\", \"alpha-admin\"))");
    assert_selects(
        &spawning_refs(&files),
        "alpha/src/bin/alpha-admin.rs",
        "alpha/tests/spawns.rs",
    );
}

fn aliased(app_manifest: &str) -> Vec<(&str, &str)> {
    vec![
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"app\", \"engine\", \"legacy\"]\n\n\
             [workspace.dependencies]\nengine = { path = \"engine\", package = \"engine-core\" }\n",
        ),
        (
            "engine/Cargo.toml",
            "[package]\nname = \"engine-core\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("engine/src/lib.rs", "pub fn run() -> i32 {\n    1\n}\n"),
        (
            "legacy/Cargo.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("legacy/src/lib.rs", "pub fn run() -> i32 {\n    2\n}\n"),
        ("app/Cargo.toml", app_manifest),
        (
            "app/tests/t.rs",
            "#[test]\nfn t() {\n    let _ = engine::run();\n}\n",
        ),
    ]
}

const APP_INHERITING: &str =
    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
     [dependencies]\nengine = { workspace = true }\n";

#[test]
fn inherited_alias_equal_to_a_member_name_selects_the_test_for_a_change_of_the_aliased_crate() {
    assert_selects(
        &aliased(APP_INHERITING),
        "engine/src/lib.rs",
        "app/tests/t.rs",
    );
}

#[test]
fn inherited_alias_equal_to_a_member_name_keeps_the_edge_of_main_to_the_member() {
    assert_selects(
        &aliased(APP_INHERITING),
        "legacy/src/lib.rs",
        "app/tests/t.rs",
    );
}

const ANSWER_FILE: &str = "pub fn answer() -> i32 {\n    42\n}\n";
const MIXED_USE_LINE: &str = "use {crate::inner::answer, engine::run};\n\n\
     pub fn both() -> i32 {\n    answer() + run()\n}\n";
const MIXED_USE_AND_MODULE_USE: &str = "use crate::inner::answer;\n\n\
     pub fn both() -> i32 {\n    answer()\n}\n\n\
     #[cfg(test)]\nmod tests {\n    use engine::run as again;\n\n    \
     #[test]\n    fn again_runs() {\n        assert_eq!(again(), 1);\n    }\n}\n";
const CALLER: &str = "app/src/caller.rs";

fn mixed_use(caller: &'static str) -> Vec<(&'static str, &'static str)> {
    let mut files = aliased(APP_INHERITING);
    files.push((
        "app/src/lib.rs",
        "#[path = \"other.rs\"]\npub mod inner;\n\nmod caller;\n",
    ));
    files.push(("app/src/other.rs", ANSWER_FILE));
    files.push((CALLER, caller));
    files
}

#[test]
fn use_line_with_an_alias_and_a_path_module_selects_the_caller_for_a_change_of_the_module_file() {
    assert_selects(&mixed_use(MIXED_USE_LINE), "app/src/other.rs", CALLER);
}

#[test]
fn use_line_with_an_alias_and_a_path_module_keeps_the_edges_of_main_to_both_crates() {
    for changed in ["legacy/src/lib.rs", "engine/src/lib.rs"] {
        assert_selects(&mixed_use(MIXED_USE_LINE), changed, CALLER);
    }
}

#[test]
fn use_line_and_a_module_use_in_one_file_select_the_caller_for_a_change_of_the_module_file() {
    assert_selects(
        &mixed_use(MIXED_USE_AND_MODULE_USE),
        "app/src/other.rs",
        CALLER,
    );
}

#[test]
fn use_line_and_a_module_use_in_one_file_select_the_caller_for_a_change_of_the_aliased_crate() {
    assert_selects(
        &mixed_use(MIXED_USE_AND_MODULE_USE),
        "engine/src/lib.rs",
        CALLER,
    );
}

#[test]
fn build_dependency_path_selects_the_build_script_for_a_change_of_the_crate() {
    assert_selects(
        &[
            ("Cargo.toml", ROOT_SHARED_APP),
            ("shared/Cargo.toml", SHARED_MANIFEST),
            ("shared/src/lib.rs", SHARED_LIB),
            (
                "app/Cargo.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [build-dependencies]\nshared = { path = \"../shared\" }\n",
            ),
            ("app/src/lib.rs", "pub fn f() {}\n"),
            (
                "app/build.rs",
                "fn main() {\n    let _ = shared::value();\n}\n",
            ),
        ],
        "shared/src/lib.rs",
        "app/build.rs",
    );
}

#[test]
fn target_dependency_path_selects_the_test_for_a_change_of_the_crate() {
    assert_selects(
        &[
            ("Cargo.toml", ROOT_SHARED_APP),
            ("shared/Cargo.toml", SHARED_MANIFEST),
            ("shared/src/lib.rs", SHARED_LIB),
            (
                "app/Cargo.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [target.'cfg(unix)'.dependencies]\nshared = { path = \"../shared\" }\n",
            ),
            ("app/src/lib.rs", "pub fn f() {}\n"),
            (
                "app/tests/t.rs",
                "#[test]\nfn t() {\n    let _ = shared::value();\n}\n",
            ),
        ],
        "shared/src/lib.rs",
        "app/tests/t.rs",
    );
}

#[test]
fn lib_path_with_a_custom_entry_selects_the_test_of_a_dependent_member() {
    assert_selects(
        &[
            ("Cargo.toml", ROOT_SHARED_APP),
            (
                "shared/Cargo.toml",
                "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [lib]\npath = \"src/entry.rs\"\n",
            ),
            ("shared/src/entry.rs", SHARED_LIB),
            ("app/Cargo.toml", APP_MANIFEST),
            ("app/src/lib.rs", "pub fn f() {}\n"),
            (
                "app/tests/t.rs",
                "#[test]\nfn t() {\n    let _ = shared::value();\n}\n",
            ),
        ],
        "shared/src/entry.rs",
        "app/tests/t.rs",
    );
}

fn root_item(user: &str) -> Vec<(&str, &str)> {
    vec![
        (
            "Cargo.toml",
            "[workspace]\nresolver = \"2\"\nmembers = [\"app\"]\n",
        ),
        (
            "app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "app/src/lib.rs",
            "mod a;\npub struct R;\npub fn helper() -> i32 {\n    1\n}\n",
        ),
        ("app/src/a.rs", user),
    ]
}

#[test]
fn crate_root_item_use_selects_the_file_of_the_user_for_a_change_of_the_root() {
    assert_selects(
        &root_item("use crate::R;\n\npub fn make() -> R {\n    R\n}\n"),
        "app/src/lib.rs",
        "app/src/a.rs",
    );
}

#[test]
fn crate_root_item_use_in_a_list_selects_the_file_of_the_user_for_a_change_of_the_root() {
    assert_selects(
        &root_item(
            "use crate::{helper, R};\n\npub fn make() -> R {\n    let _ = helper();\n    R\n}\n",
        ),
        "app/src/lib.rs",
        "app/src/a.rs",
    );
}

#[test]
fn excluded_fuzz_package_selects_its_target_for_a_change_of_the_root_library() {
    assert_selects(
        &[
            (
                "Cargo.toml",
                "[package]\nname = \"rootp\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [workspace]\nexclude = [\"fuzz\"]\n",
            ),
            ("src/lib.rs", "pub fn parse() {}\n"),
            (
                "fuzz/Cargo.toml",
                "[package]\nname = \"rootp-fuzz\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n\
                 [dependencies]\nrootp = { path = \"..\" }\n\n\
                 [[bin]]\nname = \"p\"\npath = \"fuzz_targets/p.rs\"\n",
            ),
            (
                "fuzz/fuzz_targets/p.rs",
                "fn main() {\n    rootp::parse();\n}\n",
            ),
        ],
        "src/lib.rs",
        "fuzz/fuzz_targets/p.rs",
    );
}

const NEST_DEPTH: usize = 4000;

fn concat_test_file(env_arg: &str) -> String {
    format!("#[test]\nfn t() {{\n    let _ = vec![env!({env_arg})];\n}}\n")
}

fn nested_concat_file(depth: usize) -> String {
    concat_test_file(&format!(
        "{}\"CARGO_BIN_EXE_alpha\"{}",
        "concat!(".repeat(depth),
        ")".repeat(depth)
    ))
}

fn flat_concat_file(size: usize) -> String {
    let head = "concat!(\"CARGO_BIN_EXE_alpha\"";
    let tail = ")";
    let padding = size.saturating_sub(head.len() + tail.len());
    concat_test_file(&format!("{head}{}{tail}", ", \"\"".repeat(padding / 4)))
}

fn timed_selection(test: &str, tasks: &[&str]) -> (std::time::Duration, BTreeSet<String>) {
    let repo = repo_of(&[
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("src/lib.rs", ""),
        ("src/bin/alpha.rs", "fn main() {}\n"),
        ("tests/t.rs", test),
    ]);
    let mut args = vec!["affected", "--no-cache"];
    args.extend_from_slice(tasks);
    args.extend_from_slice(&["--changed", "src/bin/alpha.rs"]);
    let mut best = std::time::Duration::MAX;
    let mut selected = BTreeSet::new();
    for _ in 0..3 {
        let start = std::time::Instant::now();
        selected = selection_of(repo.path(), &args);
        best = best.min(start.elapsed());
    }
    (best, selected)
}

fn assert_nest_is_not_slower_than_flat(tasks: &[&str]) {
    let nested = nested_concat_file(NEST_DEPTH);
    let flat = flat_concat_file(nested.len());
    let (flat_time, flat_selected) = timed_selection(&flat, tasks);
    let (nested_time, nested_selected) = timed_selection(&nested, tasks);
    assert!(
        flat_selected.contains("tests/t.rs"),
        "flat: {flat_selected:?}"
    );
    assert!(
        nested_selected.contains("tests/t.rs"),
        "nested: {nested_selected:?}"
    );
    let bound = flat_time * 8 + std::time::Duration::from_millis(200);
    assert!(
        nested_time <= bound,
        "nested concat of depth {NEST_DEPTH} took {nested_time:?}, flat file of {} bytes took {flat_time:?}, bound {bound:?}",
        nested.len()
    );
}

#[test]
fn deeply_nested_concat_is_not_slower_than_a_flat_file_with_the_default_task() {
    assert_nest_is_not_slower_than_flat(&[]);
}

#[test]
fn deeply_nested_concat_is_not_slower_than_a_flat_file_with_the_test_task() {
    assert_nest_is_not_slower_than_flat(&["--task", "test"]);
}
