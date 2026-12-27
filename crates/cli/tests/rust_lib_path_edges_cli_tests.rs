use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

struct Shape {
    name: &'static str,
    workspace: Option<&'static str>,
    lib: &'static str,
    dep: &'static str,
    specifier: &'static str,
    source: &'static str,
    both: bool,
    main_edges: &'static [(&'static str, &'static str, &'static str)],
}

#[derive(Clone, Copy)]
enum Change {
    Edit,
    Delete,
    Add,
    Rename,
}

const IMPORTER: &str = "app/tests/f.rs";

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

fn package(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn files_of(shape: &Shape, with_specifier_file: bool, with_source: bool) -> Vec<(String, String)> {
    let mut files = vec![
        (
            "app/Cargo.toml".to_owned(),
            package("app", &format!("[dependencies]\n{}\n", shape.dep)),
        ),
        ("app/src/lib.rs".to_owned(), String::new()),
        (
            IMPORTER.to_owned(),
            format!("use ::{};\n#[test]\nfn t() {{}}\n", shape.specifier),
        ),
        ("other/Cargo.toml".to_owned(), package("other", shape.lib)),
    ];
    if with_source {
        files.push((
            format!("other/{}", shape.source),
            "pub fn f() {}\n".to_owned(),
        ));
    }
    if shape.both {
        files.push(("other/src/lib.rs".to_owned(), "pub fn f() {}\n".to_owned()));
    }
    if with_specifier_file {
        files.push((shape.specifier.to_owned(), "text\n".to_owned()));
    }
    if let Some(workspace) = shape.workspace {
        files.push(("Cargo.toml".to_owned(), workspace.to_owned()));
    }
    files
}

fn write_files(root: &Path, files: &[(String, String)]) {
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
}

fn repo_of(files: &[(String, String)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_files(root, files);
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn commit_change(root: &Path, change: Change, file: &str) {
    let path = root.join(file);
    match change {
        Change::Edit => {
            let mut text = std::fs::read_to_string(&path).unwrap();
            text.push_str("\n// changed\npub fn extra() {}\n");
            std::fs::write(&path, text).unwrap();
        }
        Change::Delete => std::fs::remove_file(&path).unwrap(),
        Change::Add => std::fs::write(&path, "pub fn added() {}\n").unwrap(),
        Change::Rename => std::fs::rename(&path, root.join("moved")).unwrap(),
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "change"]);
}

fn output_of(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn selection_of(root: &Path, args: &[&str]) -> BTreeSet<String> {
    output_of(root, args)["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_owned())
        .collect()
}

fn edges_of(root: &Path, file: &str) -> BTreeSet<(String, String, String)> {
    let envelope = output_of(root, &["inspect", file, "--no-cache"]);
    let text =
        |edge: &serde_json::Value, key: &str| edge[key].as_str().unwrap_or_default().to_owned();
    envelope["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == file)
        .map(|edge| {
            (
                text(edge, "to"),
                text(edge, "kind"),
                text(edge, "rawSpecifier"),
            )
        })
        .collect()
}

fn shape_named(name: &str) -> &'static Shape {
    SHAPES
        .iter()
        .find(|shape| shape.name == name)
        .unwrap_or_else(|| panic!("no shape named {name}"))
}

fn assert_selected_after(shape: &Shape, change: Change) {
    let files = files_of(shape, !matches!(change, Change::Add), true);
    let repo = repo_of(&files);
    commit_change(repo.path(), change, shape.specifier);
    let mut missing = Vec::new();
    for args in [
        vec!["affected", "--base", "HEAD~1", "--no-cache"],
        vec![
            "affected",
            "--base",
            "HEAD~1",
            "--no-cache",
            "--task",
            "test",
        ],
    ] {
        if !selection_of(repo.path(), &args).contains(IMPORTER) {
            missing.push(args.join(" "));
        }
    }
    assert!(
        missing.is_empty(),
        "{} is not selected by: {missing:?}",
        IMPORTER
    );
}

#[test]
fn every_edge_of_main_stays_on_every_planted_shape() {
    let mut gone = Vec::new();
    for shape in SHAPES {
        let repo = repo_of(&files_of(shape, true, true));
        let edges = edges_of(repo.path(), IMPORTER);
        for (to, kind, raw) in shape.main_edges {
            let edge = (to.to_string(), kind.to_string(), raw.to_string());
            if !edges.contains(&edge) {
                gone.push(format!("{}: {edge:?} of {edges:?}", shape.name));
            }
        }
    }
    assert!(gone.is_empty(), "edges of main are gone: {gone:#?}");
}

#[test]
fn the_edge_of_main_stays_next_to_the_file_edge_of_a_lib_path_crate() {
    let shape = shape_named("excluded_app");
    let repo = repo_of(&files_of(shape, true, true));
    let edges = edges_of(repo.path(), IMPORTER);
    let unresolved = (
        "other::f".to_owned(),
        "Unresolved".to_owned(),
        "other::f".to_owned(),
    );
    assert!(
        edges.contains(&unresolved),
        "edge of main is gone: {edges:?}"
    );
    assert!(
        edges.iter().any(|edge| edge.0 == "other/src2/x.rs"),
        "file edge is missing: {edges:?}"
    );
}

#[test]
fn a_member_importer_keeps_its_edge_of_main_next_to_the_file_edge() {
    let shape = shape_named("member_both");
    let repo = repo_of(&files_of(shape, true, true));
    let edges = edges_of(repo.path(), IMPORTER);
    assert!(
        edges.iter().any(|edge| edge.1 == "Unresolved"),
        "edge of main is gone: {edges:?}"
    );
    assert!(
        edges.iter().any(|edge| edge.0 == "other/src2/x.rs"),
        "file edge is missing: {edges:?}"
    );
}

#[test]
fn a_resolved_edge_of_main_stays_when_a_lib_path_adds_an_edge() {
    let shape = shape_named("default_lib_excluded_app");
    let repo = repo_of(&files_of(shape, true, true));
    let edges = edges_of(repo.path(), IMPORTER);
    for (to, kind, raw) in shape.main_edges {
        let edge = (to.to_string(), kind.to_string(), raw.to_string());
        assert!(edges.contains(&edge), "edge of main is gone: {edges:?}");
    }
}

#[test]
fn the_literal_lib_file_stays_the_target_when_a_lib_path_names_another_file() {
    for name in [
        "both_files_member",
        "both_files_excluded_app",
        "both_files_no_workspace",
    ] {
        let shape = shape_named(name);
        let repo = repo_of(&files_of(shape, true, true));
        let edges = edges_of(repo.path(), IMPORTER);
        assert!(
            edges.contains(&(
                "other/src/lib.rs".to_owned(),
                "Resolved".to_owned(),
                "other::f".to_owned()
            )),
            "{name}: literal edge is gone: {edges:?}"
        );
    }
}

macro_rules! edit_tests {
    ($($test:ident: $shape:literal;)*) => {
        $(
            #[test]
            fn $test() {
                assert_selected_after(shape_named($shape), Change::Edit);
            }
        )*
    };
}

edit_tests! {
    excluded_importer_is_selected_by_a_change_of_the_root_file: "excluded_app";
    importer_of_two_excluded_packages_is_selected_by_a_change_of_the_root_file: "excluded_both";
    importer_without_a_workspace_is_selected_by_a_change_of_the_root_file: "no_workspace";
    unlisted_importer_is_selected_by_a_change_of_the_root_file: "unlisted_app";
    excluded_importer_with_an_alias_is_selected_by_a_change_of_the_root_file: "alias_excluded_app";
    importer_with_an_alias_and_no_workspace_is_selected_by_a_change_of_the_root_file: "alias_no_workspace";
    excluded_importer_of_a_renamed_lib_is_selected_by_a_change_of_the_root_file: "renamed_excluded_app";
    member_importer_is_selected_by_a_change_of_the_root_file: "member_both";
}

#[test]
fn excluded_importer_is_selected_by_a_delete_of_the_root_file() {
    assert_selected_after(shape_named("excluded_app"), Change::Delete);
}

#[test]
fn excluded_importer_is_selected_by_an_add_of_the_root_file() {
    assert_selected_after(shape_named("excluded_app"), Change::Add);
}

#[test]
fn excluded_importer_is_selected_by_a_rename_of_the_root_file() {
    assert_selected_after(shape_named("excluded_app"), Change::Rename);
}

#[test]
fn importer_without_a_workspace_is_selected_by_a_delete_of_the_root_file() {
    assert_selected_after(shape_named("no_workspace"), Change::Delete);
}

#[test]
fn importer_with_an_alias_is_selected_by_an_add_of_the_root_file() {
    assert_selected_after(shape_named("alias_no_workspace"), Change::Add);
}

#[test]
fn excluded_importer_is_selected_when_the_lib_file_appears_with_the_root_file() {
    let shape = shape_named("excluded_app");
    let repo = repo_of(&files_of(shape, true, false));
    write_files(
        repo.path(),
        &[(
            format!("other/{}", shape.source),
            "pub fn f() {}\n".to_owned(),
        )],
    );
    commit_change(repo.path(), Change::Edit, shape.specifier);
    for args in [
        vec!["affected", "--base", "HEAD~1", "--no-cache"],
        vec![
            "affected",
            "--base",
            "HEAD~1",
            "--no-cache",
            "--task",
            "test",
        ],
    ] {
        assert!(
            selection_of(repo.path(), &args).contains(IMPORTER),
            "{IMPORTER} is not selected by {args:?}"
        );
    }
}

static SHAPES: &[Shape] = &[
    Shape {
        name: "member_both",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "member_app_only",
        workspace: Some("[workspace]\nmembers=[\"app\"]\nresolver=\"2\"\nexclude=[\"other\"]\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "excluded_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "excluded_both",
        workspace: Some("[workspace]\nmembers=[]\nresolver=\"2\"\nexclude=[\"app\",\"other\"]\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "no_workspace",
        workspace: None,
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "unlisted_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("other::f", "Unresolved", "other::f")],
    },
    Shape {
        name: "alias_member",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("al::f", "Unresolved", "al::f")],
    },
    Shape {
        name: "alias_member_default_lib",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("other/src/lib.rs", "Resolved", "al::f")],
    },
    Shape {
        name: "alias_excluded_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("al::f", "Unresolved", "al::f")],
    },
    Shape {
        name: "alias_excluded_app_default_lib",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("other/src/lib.rs", "Resolved", "al::f")],
    },
    Shape {
        name: "alias_no_workspace",
        workspace: None,
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("al::f", "Unresolved", "al::f")],
    },
    Shape {
        name: "alias_no_workspace_default_lib",
        workspace: None,
        lib: "",
        dep: "al={path=\"../other\",package=\"other\"}",
        specifier: "al::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("other/src/lib.rs", "Resolved", "al::f")],
    },
    Shape {
        name: "renamed_member",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\nname=\"ren\"\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[],
    },
    Shape {
        name: "renamed_member_default_lib",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\nname=\"ren\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[],
    },
    Shape {
        name: "renamed_excluded_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "[lib]\nname=\"ren\"\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("ren::f", "Unresolved", "ren::f")],
    },
    Shape {
        name: "renamed_excluded_app_default_lib",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "[lib]\nname=\"ren\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("ren::f", "Unresolved", "ren::f")],
    },
    Shape {
        name: "renamed_no_workspace",
        workspace: None,
        lib: "[lib]\nname=\"ren\"\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src2/x.rs",
        both: false,
        main_edges: &[("ren::f", "Unresolved", "ren::f")],
    },
    Shape {
        name: "renamed_no_workspace_default_lib",
        workspace: None,
        lib: "[lib]\nname=\"ren\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "ren::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("ren::f", "Unresolved", "ren::f")],
    },
    Shape {
        name: "both_files_member",
        workspace: Some("[workspace]\nmembers=[\"app\", \"other\"]\nresolver=\"2\"\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: true,
        main_edges: &[("other/src/lib.rs", "Resolved", "other::f")],
    },
    Shape {
        name: "both_files_excluded_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: true,
        main_edges: &[("other/src/lib.rs", "Resolved", "other::f")],
    },
    Shape {
        name: "both_files_no_workspace",
        workspace: None,
        lib: "[lib]\npath=\"src2/x.rs\"\n",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src2/x.rs",
        both: true,
        main_edges: &[("other/src/lib.rs", "Resolved", "other::f")],
    },
    Shape {
        name: "default_lib_excluded_app",
        workspace: Some("[workspace]\nmembers=[\"other\"]\nresolver=\"2\"\nexclude=[\"app\"]\n"),
        lib: "",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("other/src/lib.rs", "Resolved", "other::f")],
    },
    Shape {
        name: "default_lib_no_workspace",
        workspace: None,
        lib: "",
        dep: "other={path=\"../other\"}",
        specifier: "other::f",
        source: "src/lib.rs",
        both: false,
        main_edges: &[("other/src/lib.rs", "Resolved", "other::f")],
    },
];
