#![cfg(unix)]

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use soll_core::OsFs;
use soll_discovery::cargo::cargo_member_dirs;
use tempfile::TempDir;

struct Layout {
    base: String,
    files: Vec<(String, String)>,
    links: Vec<(String, String)>,
}

fn package(name: &str, extra: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}\n[lib]\npath = \"lib.rs\"\n"
    )
}

fn layout(files: &[(&str, String)]) -> Layout {
    Layout {
        base: String::new(),
        files: files
            .iter()
            .map(|(dir, manifest)| (format!("{dir}/Cargo.toml"), manifest.clone()))
            .collect(),
        links: Vec::new(),
    }
}

fn materialize(layout: &Layout) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    for (path, content) in &layout.files {
        let full = root.join(path.trim_start_matches('/'));
        std::fs::create_dir_all(full.parent().expect("a parent")).unwrap();
        std::fs::write(&full, content).unwrap();
        if content.contains("[package]") {
            std::fs::write(full.with_file_name("lib.rs"), "").unwrap();
        }
    }
    for (link, target) in &layout.links {
        let link = root.join(link);
        std::fs::create_dir_all(link.parent().expect("a parent")).unwrap();
        std::os::unix::fs::symlink(target, link).unwrap();
    }
    repository
}

fn relative(root: &Path, dir: &Path) -> String {
    if let Ok(rel) = dir.strip_prefix(root) {
        return rel.to_string_lossy().into_owned();
    }
    match root
        .parent()
        .and_then(|parent| dir.strip_prefix(parent).ok())
    {
        Some(rel) => format!("../{}", rel.to_string_lossy()),
        None => dir.to_string_lossy().into_owned(),
    }
}

fn soll_members(root: &Path) -> BTreeSet<String> {
    cargo_member_dirs(root, &OsFs)
        .expect("a manifest at the root")
        .iter()
        .map(|dir| relative(root, dir))
        .collect()
}

fn cargo_members(root: &Path) -> Result<BTreeSet<String>, String> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
        ])
        .current_dir(root)
        .output()
        .expect("spawn cargo metadata");
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let members: BTreeSet<&str> = metadata["workspace_members"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|id| id.as_str())
        .collect();
    Ok(metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|package| members.contains(package["id"].as_str().unwrap()))
        .map(|package| {
            let manifest = Path::new(package["manifest_path"].as_str().unwrap());
            relative(root, manifest.parent().unwrap())
        })
        .collect())
}

fn expected(dirs: &[&str]) -> BTreeSet<String> {
    dirs.iter().map(|dir| dir.to_string()).collect()
}

fn check(layout: &Layout, want: &[&str]) {
    let repository = materialize(layout);
    let root = repository.path().canonicalize().unwrap().join(&layout.base);
    let soll = soll_members(&root);
    let cargo = cargo_members(&root);
    eprintln!("soll:  {soll:?}\ncargo: {cargo:?}");
    assert_eq!(cargo, Ok(expected(want)), "cargo metadata");
    assert_eq!(soll, expected(want), "soll members");
}

fn ws(extra: &str) -> String {
    format!("[workspace]\n{extra}")
}

fn dep(name: &str, path: &str) -> String {
    format!("{name} = {{ path = \"{path}\" }}\n")
}

#[test]
fn a_double_star_pattern_matches_packages_at_any_depth() {
    let fs = layout(&[
        ("", ws("members = [\"crates/**\"]\n")),
        ("crates/a", package("a", "")),
        ("crates/group", package("group", "")),
        ("crates/group/deep", package("deep", "")),
        ("crates/group/deeper", package("deeper", "")),
        ("crates/group/deeper/deepest", package("deepest", "")),
    ]);

    check(
        &fs,
        &[
            "crates/a",
            "crates/group",
            "crates/group/deep",
            "crates/group/deeper",
            "crates/group/deeper/deepest",
        ],
    );
}

#[test]
fn a_bare_double_star_pattern_matches_every_package() {
    let fs = layout(&[
        ("", ws("members = [\"**\"]\n")),
        ("a", package("a", "")),
        ("crates", package("crates", "")),
        ("crates/b", package("b", "")),
    ]);

    check(&fs, &["a", "crates", "crates/b"]);
}

#[test]
fn a_pattern_with_a_dot_prefix_matches_like_one_without() {
    let fs = layout(&[
        ("", ws("members = [\"./crates/*\"]\n")),
        ("crates/a", package("a", "")),
    ]);

    check(&fs, &["crates/a"]);
}

#[test]
fn a_pattern_with_a_trailing_slash_matches_the_directories() {
    let fs = layout(&[
        ("", ws("members = [\"crates/*/\"]\n")),
        ("crates/a", package("a", "")),
    ]);

    check(&fs, &["crates/a"]);
}

#[test]
fn a_question_mark_matches_one_character() {
    let fs = layout(&[
        ("", ws("members = [\"crates/?\"]\n")),
        ("crates/a", package("a", "")),
        ("crates/bb", package("bb", "")),
    ]);

    check(&fs, &["crates/a"]);
}

#[test]
fn a_character_class_matches_the_listed_characters() {
    let fs = layout(&[
        ("", ws("members = [\"crates/[ab]\"]\n")),
        ("crates/a", package("a", "")),
        ("crates/b", package("b", "")),
        ("crates/c", package("c", "")),
    ]);

    check(&fs, &["crates/a", "crates/b"]);
}

#[test]
fn a_dev_dependency_below_the_root_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package("a", &format!("\n[dev-dependencies]\n{}", dep("d", "../d"))),
        ),
        ("d", package("d", "")),
    ]);

    check(&fs, &["a", "d"]);
}

#[test]
fn a_build_dependency_below_the_root_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package(
                "a",
                &format!("\n[build-dependencies]\n{}", dep("b", "../b")),
            ),
        ),
        ("b", package("b", "")),
    ]);

    check(&fs, &["a", "b"]);
}

#[test]
fn a_target_dependency_below_the_root_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package(
                "a",
                &format!("\n[target.'cfg(unix)'.dependencies]\n{}", dep("u", "../u")),
            ),
        ),
        ("u", package("u", "")),
    ]);

    check(&fs, &["a", "u"]);
}

#[test]
fn a_path_dependency_of_a_path_dependency_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package("a", &format!("\n[dependencies]\n{}", dep("b", "../b"))),
        ),
        (
            "b",
            package("b", &format!("\n[dependencies]\n{}", dep("c", "../c"))),
        ),
        ("c", package("c", "")),
    ]);

    check(&fs, &["a", "b", "c"]);
}

#[test]
fn a_renamed_path_dependency_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package(
                "a",
                "\n[dependencies]\nalias = { package = \"real\", path = \"../real\" }\n",
            ),
        ),
        ("real", package("real", "")),
    ]);

    check(&fs, &["a", "real"]);
}

#[test]
fn a_workspace_dependency_with_a_path_is_a_member_when_inherited() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[workspace.dependencies]\nw = { path = \"w\" }\n"),
        ),
        ("a", package("a", "\n[dependencies]\nw.workspace = true\n")),
        ("w", package("w", "")),
    ]);

    check(&fs, &["a", "w"]);
}

#[test]
fn a_workspace_dependency_that_no_member_uses_is_not_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[workspace.dependencies]\nw = { path = \"w\" }\n"),
        ),
        ("a", package("a", "")),
        ("w", package("w", "")),
    ]);

    check(&fs, &["a"]);
}

#[test]
fn a_package_that_names_the_root_as_its_workspace_is_not_a_member_by_itself() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        ("a", package("a", "")),
        ("b", package("b", "workspace = \"..\"\n")),
    ]);

    check(&fs, &["a"]);
}

#[test]
fn a_nested_workspace_below_a_member_is_not_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        ("a", package("a", "")),
        ("a/inner", package("inner", "\n[workspace]\n")),
    ]);

    check(&fs, &["a"]);
}

#[test]
fn a_double_star_between_components_matches_zero_or_more_directories() {
    let fs = layout(&[
        ("", ws("members = [\"crates/**/leaf\"]\n")),
        ("crates/leaf", package("l0", "")),
        ("crates/x/leaf", package("l1", "")),
        ("crates/x/y/leaf", package("l2", "")),
        ("crates/x/y/other", package("o", "")),
    ]);

    check(&fs, &["crates/leaf", "crates/x/leaf", "crates/x/y/leaf"]);
}

#[test]
fn an_excluded_parent_of_a_literal_member_leaves_the_member() {
    let fs = layout(&[
        ("", ws("members = [\"tools/x\"]\nexclude = [\"tools\"]\n")),
        ("tools/x", package("x", "")),
        ("tools/y", package("y", "")),
    ]);

    check(&fs, &["tools/x"]);
}

#[test]
fn a_symlinked_directory_matched_by_a_glob_is_a_member() {
    let mut fs = layout(&[
        ("", ws("members = [\"crates/*\"]\n")),
        ("real/a", package("a", "")),
    ]);
    fs.links.push(("crates/link".into(), "../real/a".into()));

    check(&fs, &["crates/link"]);
}

#[test]
fn a_symlinked_directory_named_in_members_is_a_member() {
    let mut fs = layout(&[
        ("", ws("members = [\"linked\"]\n")),
        ("real/a", package("a", "")),
    ]);
    fs.links.push(("linked".into(), "real/a".into()));

    check(&fs, &["linked"]);
}

#[test]
fn a_patch_path_below_the_root_is_not_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[patch.crates-io]\np = { path = \"p\" }\n"),
        ),
        ("a", package("a", "")),
        ("p", package("p", "")),
    ]);

    check(&fs, &["a"]);
}

#[test]
fn an_inherited_dev_dependency_with_a_path_is_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[workspace.dependencies]\nw = { path = \"w\" }\n"),
        ),
        (
            "a",
            package("a", "\n[dev-dependencies]\nw.workspace = true\n"),
        ),
        ("w", package("w", "")),
    ]);

    check(&fs, &["a", "w"]);
}

#[test]
fn an_inherited_target_dependency_with_a_path_is_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[workspace.dependencies]\nw = { path = \"w\" }\n"),
        ),
        (
            "a",
            package(
                "a",
                "\n[target.'cfg(unix)'.build-dependencies]\nw.workspace = true\n",
            ),
        ),
        ("w", package("w", "")),
    ]);

    check(&fs, &["a", "w"]);
}

#[test]
fn a_renamed_inherited_dependency_is_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"a\"]\n\n[workspace.dependencies]\nalias = { package = \"real\", path = \"real\" }\n"),
        ),
        ("a", package("a", "\n[dependencies]\nalias.workspace = true\n")),
        ("real", package("real", "")),
    ]);

    check(&fs, &["a", "real"]);
}

#[test]
fn a_dependency_path_with_a_dot_and_a_trailing_slash_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\n")),
        (
            "a",
            package("a", "\n[dependencies]\nb = { path = \"./../x/../b/\" }\n"),
        ),
        ("b", package("b", "")),
        ("x", package("x", "")),
    ]);

    check(&fs, &["a", "b"]);
}

#[test]
fn a_dependency_of_an_excluded_path_dependency_is_not_followed() {
    let fs = layout(&[
        ("", ws("members = [\"a\"]\nexclude = [\"ex\"]\n")),
        (
            "a",
            package("a", &format!("\n[dependencies]\n{}", dep("ex", "../ex"))),
        ),
        (
            "ex",
            package("ex", &format!("\n[dependencies]\n{}", dep("z", "../z"))),
        ),
        ("z", package("z", "")),
    ]);

    check(&fs, &["a"]);
}

#[test]
fn an_exclude_entry_with_a_dot_and_a_trailing_slash_excludes_the_path() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"crates/*\"]\nexclude = [\"./crates/skip/\"]\n"),
        ),
        ("crates/a", package("a", "")),
        ("crates/skip", package("skip", "")),
    ]);

    check(&fs, &["crates/a"]);
}

#[test]
fn a_member_entry_with_a_trailing_slash_and_a_parent_component_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"crates/b/../a/\"]\n")),
        ("crates/a", package("a", "")),
        ("crates/b", package("b", "")),
    ]);

    check(&fs, &["crates/a"]);
}

#[test]
fn a_hidden_directory_matched_by_a_star_is_a_member() {
    let fs = layout(&[
        ("", ws("members = [\"crates/*\"]\n")),
        ("crates/a", package("a", "")),
        ("crates/.h", package("h", "")),
    ]);

    check(&fs, &["crates/a", "crates/.h"]);
}

#[test]
fn a_file_matched_by_a_star_is_skipped() {
    let mut fs = layout(&[
        ("", ws("members = [\"crates/*\"]\n")),
        ("crates/a", package("a", "")),
    ]);
    fs.files.push(("crates/README.md".into(), "text".into()));

    check(&fs, &["crates/a"]);
}

#[test]
fn a_dot_member_names_the_root_package() {
    let fs = layout(&[
        (
            "",
            package("root", "\n[workspace]\nmembers = [\".\", \"a\"]\n"),
        ),
        ("a", package("a", "")),
    ]);

    check(&fs, &["", "a"]);
}

#[test]
fn a_literal_member_outside_the_root_is_a_member() {
    let mut fs = layout(&[
        ("ws", ws("members = [\"../outside\"]\n")),
        ("outside", package("outside", "workspace = \"../ws\"\n")),
    ]);
    fs.base = "ws".into();

    check(&fs, &["../outside"]);
}

#[test]
fn a_dependency_of_a_dependency_outside_the_root_is_followed_back_into_the_root() {
    let mut fs = layout(&[
        ("ws", ws("members = [\"a\"]\n")),
        (
            "ws/a",
            package(
                "a",
                &format!("\n[dependencies]\n{}", dep("out", "../../out")),
            ),
        ),
        (
            "out",
            package("out", &format!("\n[dependencies]\n{}", dep("z", "../ws/z"))),
        ),
        ("ws/z", package("z", "")),
    ]);
    fs.base = "ws".into();

    check(&fs, &["a"]);
}

#[test]
fn a_manifest_with_inherited_or_missing_package_fields_is_a_member() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"crates/*\"]\n\n[workspace.package]\nversion = \"1.2.3\"\nedition = \"2021\"\nlicense = \"MIT\"\nauthors = [\"a\"]\nrust-version = \"1.70\"\n\n[workspace.lints.rust]\nunused = \"warn\"\n"),
        ),
        (
            "crates/inherits",
            "[package]\nname = \"inherits\"\nversion.workspace = true\nedition.workspace = true\nlicense.workspace = true\nauthors.workspace = true\nrust-version.workspace = true\n\n[lints]\nworkspace = true\n\n[lib]\npath = \"lib.rs\"\n".to_string(),
        ),
        (
            "crates/noversion",
            "[package]\nname = \"noversion\"\n\n[lib]\npath = \"lib.rs\"\n".to_string(),
        ),
        (
            "crates/features",
            "cargo-features = []\n\n[package]\nname = \"features\"\nversion = \"0.1.0\"\nedition = \"2021\"\nmetadata-x = 1\n\n[package.metadata.docs]\nrs = true\n\n[features]\ndefault = []\nextra = []\n\n[lib]\npath = \"lib.rs\"\n".to_string(),
        ),
        (
            "crates/bins",
            "[package]\nname = \"bins\"\nversion = \"0.1.0\"\nedition = \"2021\"\nautobins = false\n\n[[bin]]\nname = \"b\"\npath = \"lib.rs\"\n".to_string(),
        ),
    ]);

    check(
        &fs,
        &[
            "crates/bins",
            "crates/features",
            "crates/inherits",
            "crates/noversion",
        ],
    );
}

#[test]
fn a_double_star_pattern_skips_an_excluded_path_and_the_packages_below_it() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"crates/**\"]\nexclude = [\"crates/g/skip\"]\n"),
        ),
        ("crates/g", package("g", "")),
        ("crates/g/keep", package("keep", "")),
        ("crates/g/skip", package("skip", "")),
        ("crates/g/skip/below", package("below", "")),
    ]);

    check(&fs, &["crates/g", "crates/g/keep"]);
}

#[test]
fn a_double_star_pattern_keeps_a_literal_member_below_an_excluded_path() {
    let fs = layout(&[
        (
            "",
            ws("members = [\"crates/**\", \"crates/g/skip/below\"]\nexclude = [\"crates/g/skip\"]\n"),
        ),
        ("crates/g", package("g", "")),
        ("crates/g/skip", package("skip", "")),
        ("crates/g/skip/below", package("below", "")),
    ]);

    check(&fs, &["crates/g", "crates/g/skip/below"]);
}

#[test]
fn a_double_star_pattern_follows_a_symlinked_directory_into_its_packages() {
    let mut fs = layout(&[
        ("", ws("members = [\"crates/**\"]\n")),
        ("crates/g", package("g", "")),
        ("real/c", package("c", "")),
        ("real/c/d", package("d", "")),
    ]);
    fs.links
        .push(("crates/g/lnk".into(), "../../real/c".into()));

    check(&fs, &["crates/g", "crates/g/lnk", "crates/g/lnk/d"]);
}

#[test]
fn a_double_star_pattern_finishes_below_a_symlink_loop() {
    let mut fs = layout(&[
        ("", ws("members = [\"crates/**\"]\n")),
        ("crates/a", package("a", "")),
    ]);
    fs.links.push(("crates/a/l1".into(), "..".into()));
    fs.links.push(("crates/a/l2".into(), "..".into()));
    let repository = materialize(&fs);
    let root = repository.path().canonicalize().unwrap();

    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(soll_members(&root));
    });
    let members = receiver
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("member expansion finishes within 10 s");

    assert_eq!(members, expected(&["crates/a"]));
}

#[test]
fn a_double_star_pattern_skips_a_symlink_to_the_directory_that_holds_it() {
    let mut fs = layout(&[
        ("", ws("members = [\"crates/**\"]\n")),
        ("crates/g", package("g", "")),
    ]);
    fs.links.push(("crates/g/loop".into(), ".".into()));
    let repository = materialize(&fs);
    let root = repository.path().canonicalize().unwrap();

    assert_eq!(soll_members(&root), expected(&["crates/g"]));
    assert!(cargo_members(&root).is_err(), "cargo rejects the layout");
}
