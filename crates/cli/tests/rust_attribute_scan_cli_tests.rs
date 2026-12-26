use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const WORKSPACE_MANIFEST: &str = "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\n";
const PACKAGE_MANIFEST: &str =
    "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const THING_TEST: &str =
    "use fixture::Thing;\n\n#[test]\nfn thing_exists() {\n    let _ = Thing;\n}\n";

fn crate_with_sources(lib: &str, sources: &[(&str, &str)]) -> TempDir {
    let mut files = vec![
        ("Cargo.toml".to_string(), WORKSPACE_MANIFEST.to_string()),
        (
            "crates/fixture/Cargo.toml".to_string(),
            PACKAGE_MANIFEST.to_string(),
        ),
        ("crates/fixture/src/lib.rs".to_string(), lib.to_string()),
        (
            "crates/fixture/tests/thing_test.rs".to_string(),
            THING_TEST.to_string(),
        ),
    ];
    for (path, content) in sources {
        files.push((format!("crates/fixture/src/{path}"), content.to_string()));
    }
    committed(&files)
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

fn committed(files: &[(String, String)]) -> TempDir {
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

fn soll(root: &Path, args: &[&str], lookup: Option<&str>) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(args).current_dir(root);
    if let Some(lookup) = lookup {
        command.env("SOLL_RUST_LOOKUP", lookup);
    }
    let output = command.output().expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    envelope["data"].clone()
}

fn selected_files(root: &Path, changed: &str, lookup: Option<&str>) -> BTreeSet<String> {
    soll(root, &["affected", "--changed", changed], lookup)["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn annotations(root: &Path, file: &str) -> serde_json::Value {
    let data = soll(root, &["inspect", "--no-cache", file], None);
    data["nodes"]
        .as_array()
        .expect("nodes must be an array")
        .iter()
        .find(|node| node["path"] == file)
        .map(|node| node["annotations"].clone())
        .expect("the file must be a node")
}

fn edges(root: &Path, file: &str) -> BTreeSet<String> {
    soll(root, &["inspect", "--no-cache", file], None)["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| {
            format!(
                "{} ({}) {}",
                edge["to"].as_str().unwrap_or_default(),
                edge["rawSpecifier"].as_str().unwrap_or_default(),
                edge["kind"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

const CFG_PAIR: &str = "#[cfg(unix)]\nmod imp;\n#[cfg(windows)]\n#[path = \"win.rs\"]\nmod imp;\n";
const SRC: &str = "pub struct Thing;\n";

fn path_of(file: &str) -> String {
    format!("crates/fixture/src/{file}")
}

#[test]
fn rust_lookup_main_keeps_the_edge_to_each_file_of_a_repeated_mod_name() {
    let repo = crate_with_sources(CFG_PAIR, &[("imp.rs", SRC), ("win.rs", SRC)]);
    let expected = |file: &str| {
        BTreeSet::from([
            path_of("lib.rs"),
            path_of(file),
            "crates/fixture/tests/thing_test.rs".to_string(),
        ])
    };

    let plain = selected_files(repo.path(), &path_of("imp.rs"), Some("main"));
    let path_file = selected_files(repo.path(), &path_of("win.rs"), Some("main"));

    assert_eq!(plain, expected("imp.rs"));
    assert_eq!(path_file, expected("win.rs"));
}

#[test]
fn rust_cfg_fact_of_a_cfg_pair_keeps_the_condition_of_each_declaration() {
    let repo = crate_with_sources(CFG_PAIR, &[("imp.rs", SRC), ("win.rs", SRC)]);

    let facts = annotations(repo.path(), &path_of("lib.rs"));

    let single = crate_with_sources("#[cfg(unix)]\nmod imp;\n", &[("imp.rs", SRC)]);
    let single_facts = annotations(single.path(), &path_of("lib.rs"));
    assert_eq!(
        single_facts["rust.cfg"]["imp"], "unix",
        "control: {single_facts}"
    );

    let condition = facts["rust.cfg"]["imp"].as_str().unwrap_or_default();
    assert!(
        condition.contains("unix") && condition.contains("windows"),
        "rust.cfg of imp: {}",
        facts["rust.cfg"]
    );
}

#[test]
fn rust_macro_use_before_a_comment_keeps_the_dynamic_edge_of_the_extern_crate() {
    let plain = "#[macro_use]\nextern crate other;\n";
    let commented = "#[macro_use]\n// Note.\nextern crate other;\n";
    let disabled = "// #[macro_use]\nextern crate other;\n";
    let repo = crate_with_sources(
        "pub mod plain;\npub mod commented;\npub mod disabled;\n",
        &[
            ("plain.rs", plain),
            ("commented.rs", commented),
            ("disabled.rs", disabled),
        ],
    );
    let root = repo.path();
    std::fs::create_dir_all(root.join("crates/other/src")).unwrap();
    std::fs::write(
        root.join("crates/other/Cargo.toml"),
        "[package]\nname = \"other\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("crates/other/src/lib.rs"),
        "#[macro_export]\nmacro_rules! mac { () => {}; }\n",
    )
    .unwrap();
    std::fs::write(root.join("crates/fixture/Cargo.toml"), "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nother = { path = \"../other\" }\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "other"]);

    let plain_edges = edges(root, &path_of("plain.rs"));
    let commented_edges = edges(root, &path_of("commented.rs"));

    assert_eq!(
        plain_edges,
        BTreeSet::from([
            "crates/other/src/lib.rs (other) Dynamic".to_string(),
            "crates/other/src/lib.rs (other) Resolved".to_string(),
        ])
    );
    assert_eq!(commented_edges, plain_edges);
    assert_eq!(
        edges(root, &path_of("disabled.rs")),
        BTreeSet::from(["crates/other/src/lib.rs (other) Resolved".to_string()])
    );
}

#[test]
fn rust_cfg_test_mod_before_a_comment_marks_its_use_items_as_test_only() {
    let control = crate_with_sources("#[cfg(test)]\nmod tests {\n    use crate::a::b;\n}\n", &[]);
    let commented = crate_with_sources(
        "#[cfg(test)]\n// Note.\nmod tests {\n    use crate::a::b;\n}\n",
        &[],
    );

    let control_facts = annotations(control.path(), &path_of("lib.rs"));
    let commented_facts = annotations(commented.path(), &path_of("lib.rs"));

    assert_eq!(
        control_facts["rust.cfg"]["b"], "test",
        "control: {control_facts}"
    );
    assert_eq!(
        commented_facts["rust.cfg"]["b"], "test",
        "facts: {commented_facts}"
    );

    let disabled = crate_with_sources(
        "// #[cfg(test)]\nmod tests {\n    use crate::a::b;\n}\n",
        &[],
    );
    let disabled_facts = annotations(disabled.path(), &path_of("lib.rs"));
    assert!(
        disabled_facts["rust.cfg"]["b"].is_null(),
        "disabled: {disabled_facts}"
    );
}

#[test]
fn rust_cfg_test_mod_before_a_comment_is_a_test_module() {
    let control = crate_with_sources(
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
        &[],
    );
    let commented = crate_with_sources(
        "#[cfg(test)]\n// Note.\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
        &[],
    );

    let control_facts = annotations(control.path(), &path_of("lib.rs"));
    let commented_facts = annotations(commented.path(), &path_of("lib.rs"));

    assert_eq!(
        control_facts["rust.has_test_module"], true,
        "control: {control_facts}"
    );
    assert_eq!(
        commented_facts["rust.has_test_module"], true,
        "facts: {commented_facts}"
    );

    let disabled = crate_with_sources(
        "// #[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n",
        &[],
    );
    let disabled_facts = annotations(disabled.path(), &path_of("lib.rs"));
    assert_ne!(
        disabled_facts["rust.has_test_module"], true,
        "disabled: {disabled_facts}"
    );
}

#[test]
fn rust_test_fn_before_a_comment_is_counted_as_a_test() {
    let control = crate_with_sources("#[test]\nfn t() {}\n", &[]);
    let commented = crate_with_sources("#[test]\n// Note.\nfn t() {}\n", &[]);

    let control_facts = annotations(control.path(), &path_of("lib.rs"));
    let commented_facts = annotations(commented.path(), &path_of("lib.rs"));

    assert_eq!(
        control_facts["rust.test_fn_count"], 1,
        "control: {control_facts}"
    );
    assert_eq!(
        commented_facts["rust.test_fn_count"], 1,
        "facts: {commented_facts}"
    );

    for source in [
        "#[test]\n/* Note. */\nfn t() {}\n",
        "#[test]\n/// Doc.\n#[ignore]\n// Note.\nfn t() {}\n",
    ] {
        let repo = crate_with_sources(source, &[]);
        let facts = annotations(repo.path(), &path_of("lib.rs"));
        assert_eq!(facts["rust.test_fn_count"], 1, "{source}: {facts}");
    }

    for source in ["// #[test]\nfn t() {}\n", "/* #[test] */\nfn t() {}\n"] {
        let repo = crate_with_sources(source, &[]);
        let facts = annotations(repo.path(), &path_of("lib.rs"));
        assert!(facts["rust.test_fn_count"].is_null(), "{source}: {facts}");
    }
}
