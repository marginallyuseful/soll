use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

type Files = Vec<(String, String)>;
type Row = (&'static str, &'static str, &'static str);

fn file(path: &str, content: &str) -> (String, String) {
    (path.to_string(), content.to_string())
}

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn unit_test(name: &str) -> String {
    format!("#[cfg(test)]\nmod tests {{\n    #[test]\n    fn {name}() {{}}\n}}\n")
}

fn prefixed(dir: &str, path: &str) -> String {
    if dir.is_empty() {
        path.to_string()
    } else {
        format!("{dir}/{path}")
    }
}

fn krate(dir: &str, name: &str, extra: &str, uses: &[&str]) -> Files {
    let identifier = name.replace('-', "_");
    let imports: String = uses
        .iter()
        .map(|used| format!("use {used}::dep as _d{used};\n"))
        .collect();
    vec![
        file(&prefixed(dir, "Cargo.toml"), &manifest(name, extra)),
        file(
            &prefixed(dir, "src/lib.rs"),
            &format!(
                "pub mod dep;\n{imports}{}",
                unit_test(&format!("l_{identifier}"))
            ),
        ),
        file(
            &prefixed(dir, "src/dep.rs"),
            &format!("pub fn v() {{}}\n{}", unit_test("t")),
        ),
        file(
            &prefixed(dir, "tests/it.rs"),
            &format!("use {identifier}::dep;\n#[test]\nfn i() {{}}\n"),
        ),
    ]
}

fn bare_krate(dir: &str, name: &str) -> Files {
    vec![
        file(&prefixed(dir, "Cargo.toml"), &manifest(name, "")),
        file(&prefixed(dir, "src/lib.rs"), "pub mod dep;\n"),
        file(&prefixed(dir, "src/dep.rs"), "pub fn v() {}\n"),
    ]
}

fn workspace(members: &[&str], extra: &str, root_package: Option<String>) -> String {
    let list: Vec<String> = members
        .iter()
        .map(|member| format!("\"{member}\""))
        .collect();
    format!(
        "{}[workspace]\nmembers = [{}]\n{extra}",
        root_package.unwrap_or_default(),
        list.join(", ")
    )
}

fn with_manifest(manifest_path: &str, content: String, parts: Vec<Files>) -> Files {
    let mut files: Files = parts.into_iter().flatten().collect();
    files.push(file(manifest_path, &content));
    files
}

fn nested_workspace() -> Files {
    let mut files = krate("sub/a", "a", "[dependencies]\nb.workspace = true\n", &["b"]);
    files.extend(krate("sub/b", "b", "", &[]));
    files.push(file(
        "sub/Cargo.toml",
        &workspace(
            &["a", "b"],
            "[workspace.dependencies]\nb = { path = \"b\" }\n",
            None,
        ),
    ));
    files
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
fn make_link(target: &str, link: &Path) {
    std::os::unix::fs::symlink(target, link).unwrap();
}

#[cfg(not(unix))]
fn make_link(_target: &str, _link: &Path) {
    unimplemented!("symlink layouts need unix")
}

fn committed_with_links(files: &[(String, String)], links: &[(&str, &str)], sub: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let base = dir.path().to_string_lossy().into_owned();
    for (path, content) in files {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content.replace("@BASE@", &base)).unwrap();
    }
    for (path, target) in links {
        let full = dir.path().join(path);
        std::fs::create_dir_all(full.parent().expect("link path has a parent")).unwrap();
        make_link(target, &full);
    }
    let root = dir.path().join(sub);
    git(&root, &["init", "--initial-branch=main"]);
    git(&root, &["config", "user.email", "test@test.com"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "init"]);
    dir
}

struct Selection {
    files: BTreeSet<String>,
    filters: BTreeSet<String>,
}

fn affected(root: &Path, changed: &str) -> Selection {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--task",
            "test",
            "--changed",
            changed,
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let entries = json["data"]["files"]
        .as_array()
        .expect("files must be an array");
    Selection {
        files: entries
            .iter()
            .map(|entry| entry["path"].as_str().expect("path").to_string())
            .collect(),
        filters: entries
            .iter()
            .filter_map(|entry| entry["annotations"]["rust.nextest_filter"].as_str())
            .map(str::to_string)
            .collect(),
    }
}

fn inspect_edges(root: &Path, file: &str, main_rule: bool) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command
        .args(["inspect", "--no-cache", file])
        .current_dir(root);
    if main_rule {
        command.env("SOLL_RUST_LOOKUP", "main");
    }
    let output = command.output().expect("spawn soll binary");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "soll inspect output was not valid JSON: {error}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    json["data"]["edges"]
        .as_array()
        .map(|edges| {
            edges
                .iter()
                .filter(|edge| edge["kind"] != "Unresolved")
                .map(|edge| {
                    format!(
                        "{} -> {} ({})",
                        edge["from"].as_str().unwrap_or_default(),
                        edge["to"].as_str().unwrap_or_default(),
                        edge["rawSpecifier"].as_str().unwrap_or_default()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn rust_files(root: &Path) -> Vec<String> {
    let output = Command::new("git")
        .args(["ls-files", "*.rs"])
        .current_dir(root)
        .output()
        .expect("spawn git");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

fn assert_edges_include_main_rule(root: &Path) {
    for file in rust_files(root) {
        let head = inspect_edges(root, &file, false);
        let main: BTreeSet<String> = inspect_edges(root, &file, true);
        let missing: Vec<&String> = main.difference(&head).collect();
        assert!(
            missing.is_empty(),
            "edges of the rule of main missing from the edges of inspect {file}: {missing:?}"
        );
    }
}

fn set(items: &str, separator: char) -> BTreeSet<String> {
    items
        .split(separator)
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

fn nextest_accepts(root: &Path, expression: &str) {
    let output = Command::new("cargo")
        .args(["nextest", "list", "--offline", "-E", expression])
        .env("CARGO_TARGET_DIR", root.join("target"))
        .current_dir(root)
        .output()
        .expect("spawn cargo nextest list");
    assert!(
        output.status.success(),
        "cargo nextest list -E '{expression}' failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn check(files: Files, sub: &str, rows: &[Row]) {
    check_with_links(files, &[], sub, rows);
}

fn check_with_links(files: Files, links: &[(&str, &str)], sub: &str, rows: &[Row]) {
    let repo = committed_with_links(&files, links, sub);
    let root = repo.path().join(sub);
    assert_edges_include_main_rule(&root);
    for (changed, others, filters) in rows {
        let selection = affected(&root, changed);
        let mut expected_files = set(others, ' ');
        expected_files.insert(changed.to_string());
        assert_eq!(
            selection.files, expected_files,
            "files selected by a change of {changed}"
        );
        assert_eq!(
            selection.filters,
            set(filters, ';'),
            "filters of a change of {changed}"
        );
        if std::env::var_os("SOLL_REAL_NEXTEST").is_some() && root.join("Cargo.toml").is_file() {
            for expression in &selection.filters {
                nextest_accepts(&root, expression);
            }
        }
    }
}

#[rustfmt::skip]
const ROWS_VIRT_GLOB_EXCLUDE: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/src/dep.rs", "crates/x/src/lib.rs crates/x/tests/it.rs", ""),
    ("crates/x/src/lib.rs", "crates/x/tests/it.rs", ""),
    ("crates/x/tests/it.rs", "", ""),
];

#[test]
fn layout_virt_glob_exclude() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "exclude = [\"crates/x\"]\n", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/x", "x", "", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_GLOB_EXCLUDE);
}

#[rustfmt::skip]
const ROWS_VIRT_GLOB_PATTERN: &[Row] = &[
    ("crates/bar/src/dep.rs", "crates/bar/src/lib.rs crates/bar/tests/it.rs", ""),
    ("crates/bar/src/lib.rs", "crates/bar/tests/it.rs", ""),
    ("crates/bar/tests/it.rs", "", ""),
    ("crates/foo-a/src/dep.rs", "crates/foo-a/src/lib.rs crates/foo-a/tests/it.rs", "package(foo-a); package(foo-a) & binary(it); package(foo-a) & test(/^dep::/)"),
    ("crates/foo-a/src/lib.rs", "crates/foo-a/tests/it.rs", "package(foo-a); package(foo-a) & binary(it)"),
    ("crates/foo-a/tests/it.rs", "", "package(foo-a) & binary(it)"),
];

#[test]
fn layout_virt_glob_pattern() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/foo-*"], "", None),
        vec![
            krate("crates/foo-a", "foo-a", "", &[]),
            krate("crates/bar", "bar", "", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_GLOB_PATTERN);
}

#[rustfmt::skip]
const ROWS_VIRT_STANDALONE: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("tools/s/src/dep.rs", "tools/s/src/lib.rs tools/s/tests/it.rs", ""),
    ("tools/s/src/lib.rs", "tools/s/tests/it.rs", ""),
    ("tools/s/tests/it.rs", "", ""),
];

#[test]
fn layout_virt_standalone() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("tools/s", "s", "[workspace]\n", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_STANDALONE);
}

#[rustfmt::skip]
const ROWS_ROOT_EXCLUDE: &[Row] = &[
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("tests/it.rs", "", "package(root) & binary(it)"),
    ("tools/t/src/dep.rs", "tools/t/src/lib.rs tools/t/tests/it.rs", ""),
    ("tools/t/src/lib.rs", "tools/t/tests/it.rs", ""),
    ("tools/t/tests/it.rs", "", ""),
];

#[test]
fn layout_root_exclude() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&[], "exclude = [\"tools/t\"]\n", Some(manifest("root", ""))),
        vec![krate("", "root", "", &[]), krate("tools/t", "t", "", &[])],
    );
    check(files, "", ROWS_ROOT_EXCLUDE);
}

#[rustfmt::skip]
const ROWS_ROOT_GLOB_EXCLUDE: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/src/dep.rs", "crates/x/src/lib.rs crates/x/tests/it.rs", ""),
    ("crates/x/src/lib.rs", "crates/x/tests/it.rs", ""),
    ("crates/x/tests/it.rs", "", ""),
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("tests/it.rs", "", "package(root) & binary(it)"),
];

#[test]
fn layout_root_glob_exclude() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(
            &["crates/*"],
            "exclude = [\"crates/x\"]\n",
            Some(manifest("root", "")),
        ),
        vec![
            krate("", "root", "", &[]),
            krate("crates/a", "a", "", &[]),
            krate("crates/x", "x", "", &[]),
        ],
    );
    check(files, "", ROWS_ROOT_GLOB_EXCLUDE);
}

#[rustfmt::skip]
const ROWS_MEMBER_OUTSIDE: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
];

#[test]
fn layout_member_outside() {
    let files = with_manifest(
        "ws/Cargo.toml",
        workspace(&["crates/*", "../x"], "", None),
        vec![
            krate(
                "ws/crates/a",
                "a",
                "[dependencies]\nx = { path = \"../../../x\" }\n",
                &["x"],
            ),
            krate("x", "x", "workspace = \"../ws\"\n", &[]),
        ],
    );
    check(files, "ws", ROWS_MEMBER_OUTSIDE);
}

#[rustfmt::skip]
const ROWS_MEMBER_OUTSIDE_ROOTPKG: &[Row] = &[
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("tests/it.rs", "", "package(root) & binary(it)"),
];

#[test]
fn layout_member_outside_rootpkg() {
    let files = with_manifest(
        "ws/Cargo.toml",
        workspace(
            &["../x"],
            "",
            Some(manifest(
                "root",
                "[dependencies]\nx = { path = \"../x\" }\n",
            )),
        ),
        vec![
            krate("ws", "root", "", &[]),
            krate("x", "x", "workspace = \"../ws\"\n", &[]),
        ],
    );
    check(files, "ws", ROWS_MEMBER_OUTSIDE_ROOTPKG);
}

#[rustfmt::skip]
const ROWS_NESTED_WS_UNDER_ROOTPKG: &[Row] = &[
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("sub/a/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs", ""),
    ("sub/a/src/lib.rs", "sub/a/tests/it.rs", ""),
    ("sub/a/tests/it.rs", "", ""),
    ("sub/b/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/src/lib.rs sub/b/tests/it.rs", ""),
    ("sub/b/src/lib.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/tests/it.rs", ""),
    ("sub/b/tests/it.rs", "", ""),
    ("tests/it.rs", "", "package(root) & binary(it)"),
];

#[test]
fn layout_nested_ws_under_rootpkg() {
    let files = with_manifest(
        "Cargo.toml",
        manifest("root", ""),
        vec![krate("", "root", "", &[]), nested_workspace()],
    );
    check(files, "", ROWS_NESTED_WS_UNDER_ROOTPKG);
}

#[rustfmt::skip]
const ROWS_NESTED_WS_UNDER_VIRTUAL: &[Row] = &[
    ("crates/r/src/dep.rs", "crates/r/src/lib.rs crates/r/tests/it.rs", "package(r); package(r) & binary(it); package(r) & test(/^dep::/)"),
    ("crates/r/src/lib.rs", "crates/r/tests/it.rs", "package(r); package(r) & binary(it)"),
    ("crates/r/tests/it.rs", "", "package(r) & binary(it)"),
    ("sub/a/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs", ""),
    ("sub/a/src/lib.rs", "sub/a/tests/it.rs", ""),
    ("sub/a/tests/it.rs", "", ""),
    ("sub/b/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/src/lib.rs sub/b/tests/it.rs", ""),
    ("sub/b/src/lib.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/tests/it.rs", ""),
    ("sub/b/tests/it.rs", "", ""),
];

#[test]
fn layout_nested_ws_under_virtual() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "exclude = [\"sub\"]\n", None),
        vec![krate("crates/r", "r", "", &[]), nested_workspace()],
    );
    check(files, "", ROWS_NESTED_WS_UNDER_VIRTUAL);
}

#[rustfmt::skip]
const ROWS_NESTED_WS_UNDER_ROOTWS: &[Row] = &[
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("sub/a/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs", ""),
    ("sub/a/src/lib.rs", "sub/a/tests/it.rs", ""),
    ("sub/a/tests/it.rs", "", ""),
    ("sub/b/src/dep.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/src/lib.rs sub/b/tests/it.rs", ""),
    ("sub/b/src/lib.rs", "sub/a/src/lib.rs sub/a/tests/it.rs sub/b/tests/it.rs", ""),
    ("sub/b/tests/it.rs", "", ""),
    ("tests/it.rs", "", "package(root) & binary(it)"),
];

#[test]
fn layout_nested_ws_under_rootws() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&[], "exclude = [\"sub\"]\n", Some(manifest("root", ""))),
        vec![krate("", "root", "", &[]), nested_workspace()],
    );
    check(files, "", ROWS_NESTED_WS_UNDER_ROOTWS);
}

#[rustfmt::skip]
const ROWS_STANDALONE_TREE: &[Row] = &[
    ("ex/demo/src/dep.rs", "ex/demo/src/lib.rs ex/demo/tests/it.rs", ""),
    ("ex/demo/src/lib.rs", "ex/demo/tests/it.rs", ""),
    ("ex/demo/tests/it.rs", "", ""),
    ("ex/helper/src/dep.rs", "ex/demo/src/lib.rs ex/demo/tests/it.rs ex/helper/src/lib.rs ex/helper/tests/it.rs", ""),
    ("ex/helper/src/lib.rs", "ex/demo/src/lib.rs ex/demo/tests/it.rs ex/helper/tests/it.rs", ""),
    ("ex/helper/tests/it.rs", "", ""),
    ("src/dep.rs", "src/lib.rs tests/it.rs", "package(root); package(root) & binary(it); package(root) & test(/^dep::/)"),
    ("src/lib.rs", "tests/it.rs", "package(root); package(root) & binary(it)"),
    ("tests/it.rs", "", "package(root) & binary(it)"),
];

#[test]
fn layout_standalone_tree() {
    let files = with_manifest(
        "Cargo.toml",
        manifest("root", ""),
        vec![
            krate("", "root", "", &[]),
            krate(
                "ex/demo",
                "demo",
                "[dependencies]\nhelper = { path = \"../helper\" }\n[workspace]\n",
                &["helper"],
            ),
            krate("ex/helper", "helper", "", &[]),
        ],
    );
    check(files, "", ROWS_STANDALONE_TREE);
}

#[rustfmt::skip]
const ROWS_DEFAULT_MEMBERS: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/b/src/dep.rs", "crates/b/src/lib.rs crates/b/tests/it.rs", "package(b); package(b) & binary(it); package(b) & test(/^dep::/)"),
    ("crates/b/src/lib.rs", "crates/b/tests/it.rs", "package(b); package(b) & binary(it)"),
    ("crates/b/tests/it.rs", "", "package(b) & binary(it)"),
];

#[test]
fn layout_default_members() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "default-members = [\"crates/a\"]\n", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/b", "b", "", &[]),
        ],
    );
    check(files, "", ROWS_DEFAULT_MEMBERS);
}

#[rustfmt::skip]
const ROWS_VIRT_IMPLICIT_PATHDEP: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("shared/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs shared/src/lib.rs shared/tests/it.rs", "package(a); package(a) & binary(it); package(s); package(s) & binary(it); package(s) & test(/^dep::/)"),
    ("shared/src/lib.rs", "crates/a/src/lib.rs crates/a/tests/it.rs shared/tests/it.rs", "package(a); package(a) & binary(it); package(s); package(s) & binary(it)"),
    ("shared/tests/it.rs", "", "package(s) & binary(it)"),
];

#[test]
fn layout_virt_implicit_pathdep() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a"], "", None),
        vec![
            krate(
                "crates/a",
                "a",
                "[dependencies]\ns = { path = \"../../shared\" }\n",
                &["s"],
            ),
            krate("shared", "s", "", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_IMPLICIT_PATHDEP);
}

#[rustfmt::skip]
const ROWS_VIRT_PATHDEP_EXCLUDED: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("vendor/v/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs vendor/v/src/lib.rs vendor/v/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("vendor/v/src/lib.rs", "crates/a/src/lib.rs crates/a/tests/it.rs vendor/v/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("vendor/v/tests/it.rs", "", ""),
];

#[test]
fn layout_virt_pathdep_excluded() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "exclude = [\"vendor\"]\n", None),
        vec![
            krate(
                "crates/a",
                "a",
                "[dependencies]\nv = { path = \"../../vendor/v\" }\n",
                &["v"],
            ),
            krate("vendor/v", "v", "", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_PATHDEP_EXCLUDED);
}

#[rustfmt::skip]
const ROWS_DSTAR: &[Row] = &[
    ("crates/g/a/dep.rs", "crates/g/a/lib.rs", ""),
    ("crates/g/a/lib.rs", "", ""),
    ("crates/g/lib.rs", "", ""),
];

#[test]
fn layout_dstar() {
    let files = {
        let library = "[lib]\npath = \"lib.rs\"\n";
        let mut files = vec![file("Cargo.toml", &workspace(&["crates/**"], "", None))];
        files.push(file("crates/g/a/Cargo.toml", &manifest("a", library)));
        files.push(file(
            "crates/g/a/lib.rs",
            &format!("mod dep;\n{}", unit_test("a")),
        ));
        files.push(file("crates/g/a/dep.rs", &unit_test("t")));
        files.push(file("crates/g/Cargo.toml", &manifest("g", library)));
        files.push(file("crates/g/lib.rs", &unit_test("g")));
        files
    };
    check(files, "", ROWS_DSTAR);
}

#[rustfmt::skip]
const ROWS_STARSTAR_AND_Q: &[Row] = &[
    ("crates/g/a/src/dep.rs", "crates/g/a/src/lib.rs crates/g/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/g/a/src/lib.rs", "crates/g/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/g/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("x1/a/src/dep.rs", "x1/a/src/lib.rs x1/a/tests/it.rs", "package(xa); package(xa) & binary(it); package(xa) & test(/^dep::/)"),
    ("x1/a/src/lib.rs", "x1/a/tests/it.rs", "package(xa); package(xa) & binary(it)"),
    ("x1/a/tests/it.rs", "", "package(xa) & binary(it)"),
    ("y/z/src/dep.rs", "y/z/src/lib.rs y/z/tests/it.rs", "package(yz); package(yz) & binary(it); package(yz) & test(/^dep::/)"),
    ("y/z/src/lib.rs", "y/z/tests/it.rs", "package(yz); package(yz) & binary(it)"),
    ("y/z/tests/it.rs", "", "package(yz) & binary(it)"),
];

#[test]
fn layout_starstar_and_q() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*/*", "x?/a", "y/?"], "", None),
        vec![
            krate("crates/g/a", "a", "", &[]),
            krate("x1/a", "xa", "", &[]),
            krate("y/z", "yz", "", &[]),
        ],
    );
    check(files, "", ROWS_STARSTAR_AND_Q);
}

#[rustfmt::skip]
const ROWS_CHARCLASS: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/b/src/dep.rs", "crates/b/src/lib.rs crates/b/tests/it.rs", "package(b); package(b) & binary(it); package(b) & test(/^dep::/)"),
    ("crates/b/src/lib.rs", "crates/b/tests/it.rs", "package(b); package(b) & binary(it)"),
    ("crates/b/tests/it.rs", "", "package(b) & binary(it)"),
    ("crates/c/src/dep.rs", "crates/c/src/lib.rs crates/c/tests/it.rs", ""),
    ("crates/c/src/lib.rs", "crates/c/tests/it.rs", ""),
    ("crates/c/tests/it.rs", "", ""),
];

#[test]
fn layout_charclass() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/[ab]"], "", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/b", "b", "", &[]),
            krate("crates/c", "cc", "", &[]),
        ],
    );
    check(files, "", ROWS_CHARCLASS);
}

#[rustfmt::skip]
const ROWS_VIRT_GLOB_BELOW_EXCLUDED_LITERAL: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/y/src/dep.rs", "crates/x/y/src/lib.rs crates/x/y/tests/it.rs", "package(y); package(y) & binary(it); package(y) & test(/^dep::/)"),
    ("crates/x/y/src/lib.rs", "crates/x/y/tests/it.rs", "package(y); package(y) & binary(it)"),
    ("crates/x/y/tests/it.rs", "", "package(y) & binary(it)"),
];

#[test]
fn layout_virt_glob_below_excluded_literal() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(
            &["crates/*", "crates/x/y"],
            "exclude = [\"crates/x\"]\n",
            None,
        ),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/x/y", "y", "", &[]),
        ],
    );
    check(files, "", ROWS_VIRT_GLOB_BELOW_EXCLUDED_LITERAL);
}

#[rustfmt::skip]
const ROWS_NO_ROOT_TOML: &[Row] = &[
    ("a/src/dep.rs", "a/src/lib.rs a/tests/it.rs b/src/lib.rs b/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/); package(b); package(b) & binary(it)"),
    ("a/src/lib.rs", "a/tests/it.rs b/src/lib.rs b/tests/it.rs", "package(a); package(a) & binary(it); package(b); package(b) & binary(it)"),
    ("a/tests/it.rs", "", "package(a) & binary(it)"),
    ("b/src/dep.rs", "b/src/lib.rs b/tests/it.rs", "package(b); package(b) & binary(it); package(b) & test(/^dep::/)"),
    ("b/src/lib.rs", "b/tests/it.rs", "package(b); package(b) & binary(it)"),
    ("b/tests/it.rs", "", "package(b) & binary(it)"),
];

fn crates_a_and_b() -> Files {
    let mut files = krate("a", "a", "", &[]);
    files.extend(krate(
        "b",
        "b",
        "[dependencies]\na = { path = \"../a\" }\n",
        &["a"],
    ));
    files
}

#[test]
fn layout_no_root_toml() {
    check(crates_a_and_b(), "", ROWS_NO_ROOT_TOML);
}

#[test]
fn layout_no_root_toml_selects_as_a_root_workspace_of_the_same_crates() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["a", "b"], "", None),
        vec![crates_a_and_b()],
    );
    check(files, "", ROWS_NO_ROOT_TOML);
}

#[rustfmt::skip]
const ROWS_GLOB_DOT_SLASH: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("lit/src/dep.rs", "lit/src/lib.rs lit/tests/it.rs", "package(lit); package(lit) & binary(it); package(lit) & test(/^dep::/)"),
    ("lit/src/lib.rs", "lit/tests/it.rs", "package(lit); package(lit) & binary(it)"),
    ("lit/tests/it.rs", "", "package(lit) & binary(it)"),
];

#[test]
fn layout_glob_dot_slash() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["./crates/*/", "./lit/"], "", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("lit", "lit", "", &[]),
        ],
    );
    check(files, "", ROWS_GLOB_DOT_SLASH);
}

#[rustfmt::skip]
const ROWS_V1_VIRTUAL_EXCLUDE_PATHDEP: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs crates/x/src/lib.rs", "package(a); package(a) & binary(it)"),
    ("crates/x/src/lib.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
];

#[test]
fn layout_v1_virtual_exclude_pathdep() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "exclude = [\"crates/x\"]\n", None),
        vec![
            krate(
                "crates/a",
                "a",
                "[dependencies]\nx = { path = \"../x\" }\n",
                &["x"],
            ),
            bare_krate("crates/x", "x"),
        ],
    );
    check(files, "", ROWS_V1_VIRTUAL_EXCLUDE_PATHDEP);
}

#[rustfmt::skip]
const ROWS_V2_VIRTUAL_GLOB_PATTERN_PATHDEP: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs crates/x/src/lib.rs", "package(a); package(a) & binary(it)"),
    ("crates/x/src/lib.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
];

#[test]
fn layout_v2_virtual_glob_pattern_pathdep() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a*"], "exclude = [\"crates/x\"]\n", None),
        vec![
            krate(
                "crates/a",
                "a",
                "[dependencies]\nx = { path = \"../x\" }\n",
                &["x"],
            ),
            bare_krate("crates/x", "x"),
        ],
    );
    check(files, "", ROWS_V2_VIRTUAL_GLOB_PATTERN_PATHDEP);
}

#[rustfmt::skip]
const ROWS_R1_ROOTPKG_EXCLUDE_PATHDEP: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
    ("crates/x/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs crates/x/src/lib.rs", "package(a); package(a) & binary(it)"),
    ("crates/x/src/lib.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("src/lib.rs", "", ""),
];

#[test]
fn layout_r1_rootpkg_exclude_pathdep() {
    let files = {
        let mut files = with_manifest(
            "Cargo.toml",
            workspace(
                &["crates/*"],
                "exclude = [\"crates/x\"]\n",
                Some(manifest("root", "")),
            ),
            vec![
                krate(
                    "crates/a",
                    "a",
                    "[dependencies]\nx = { path = \"../x\" }\n",
                    &["x"],
                ),
                bare_krate("crates/x", "x"),
            ],
        );
        files.push(file("src/lib.rs", ""));
        files
    };
    check(files, "", ROWS_R1_ROOTPKG_EXCLUDE_PATHDEP);
}

#[rustfmt::skip]
const ROWS_SYMLINK_MEMBER: &[Row] = &[
    ("real/x/src/dep.rs", "real/x/src/lib.rs real/x/tests/it.rs", "package(x); package(x) & binary(it); package(x) & test(/^dep::/)"),
    ("real/x/src/lib.rs", "real/x/tests/it.rs", "package(x); package(x) & binary(it)"),
    ("real/x/tests/it.rs", "", "package(x) & binary(it)"),
];

#[test]
fn layout_symlink_member_literal() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/link"], "", None),
        vec![krate("real/x", "x", "", &[])],
    );
    check_with_links(
        files,
        &[("crates/link", "../real/x")],
        "",
        ROWS_SYMLINK_MEMBER,
    );
}

#[test]
fn layout_symlink_member_glob() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "", None),
        vec![
            krate("real/x", "x", "", &[]),
            krate("crates/a", "a", "", &[]),
        ],
    );
    check_with_links(files, &[("crates/x", "../real/x")], "", ROWS_SYMLINK_MEMBER);
}

#[rustfmt::skip]
const ROWS_ABSOLUTE_MEMBER: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/it.rs", "package(a); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/it.rs", "package(a); package(a) & binary(it)"),
    ("crates/a/tests/it.rs", "", "package(a) & binary(it)"),
];

#[test]
fn layout_absolute_member() {
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["@BASE@/crates/a"], "", None),
        vec![krate("crates/a", "a", "", &[])],
    );
    check(files, "", ROWS_ABSOLUTE_MEMBER);
}

#[rustfmt::skip]
const ROWS_TARGET_DEP_BELOW_MEMBER: &[Row] = &[
    ("crates/b/src/dep.rs", "crates/a/fuzz/src/lib.rs crates/a/fuzz/tests/it.rs crates/b/src/lib.rs crates/b/tests/it.rs", "package(b); package(b) & binary(it); package(b) & test(/^dep::/)"),
    ("crates/b/src/lib.rs", "crates/a/fuzz/src/lib.rs crates/a/fuzz/tests/it.rs crates/b/tests/it.rs", "package(b); package(b) & binary(it)"),
    ("crates/a/fuzz/src/dep.rs", "crates/a/fuzz/src/lib.rs crates/a/fuzz/tests/it.rs", ""),
];

#[test]
fn layout_target_dep_below_member() {
    let fuzz = "[target.'cfg(unix)'.dependencies]\nb = { path = \"../../b\" }\n[workspace]\n";
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a", "crates/b"], "", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/b", "b", "", &[]),
            krate("crates/a/fuzz", "fz", fuzz, &["b"]),
        ],
    );
    check(files, "", ROWS_TARGET_DEP_BELOW_MEMBER);
}

#[rustfmt::skip]
const ROWS_PATCH_BELOW_MEMBER: &[Row] = &[
    ("crates/zz/src/dep.rs", "crates/a/sub/src/lib.rs crates/a/sub/tests/it.rs crates/zz/src/lib.rs crates/zz/tests/it.rs", "package(zz_core_local); package(zz_core_local) & binary(it); package(zz_core_local) & test(/^dep::/)"),
    ("crates/zz/src/lib.rs", "crates/a/sub/src/lib.rs crates/a/sub/tests/it.rs crates/zz/tests/it.rs", "package(zz_core_local); package(zz_core_local) & binary(it)"),
];

#[test]
fn layout_patch_below_member() {
    let sub = "[dependencies]\nzz_core_local = \"0.1\"\n[patch.crates-io]\nzz_core_local = { path = \"../../zz\" }\n[workspace]\n";
    let files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a", "crates/zz"], "", None),
        vec![
            krate("crates/a", "a", "", &[]),
            krate("crates/zz", "zz_core_local", "", &[]),
            krate("crates/a/sub", "sb", sub, &["zz_core_local"]),
        ],
    );
    check(files, "", ROWS_PATCH_BELOW_MEMBER);
}

#[rustfmt::skip]
const ROWS_FIXTURE_PACKAGE_INCLUDED: &[Row] = &[
    ("crates/a/src/dep.rs", "crates/a/src/lib.rs crates/a/tests/fixtures/s/src/lib.rs crates/a/tests/inc.rs crates/a/tests/it.rs", "package(a); package(a) & binary(inc); package(a) & binary(it); package(a) & test(/^dep::/)"),
    ("crates/a/src/lib.rs", "crates/a/tests/fixtures/s/src/lib.rs crates/a/tests/inc.rs crates/a/tests/it.rs", "package(a); package(a) & binary(inc); package(a) & binary(it)"),
    ("crates/a/tests/fixtures/s/src/lib.rs", "crates/a/tests/inc.rs", "package(a) & binary(inc)"),
    ("crates/a/tests/inc.rs", "", "package(a) & binary(inc)"),
];

#[test]
fn layout_fixture_package_included_by_member_test() {
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a"], "", None),
        vec![krate("crates/a", "a", "", &[])],
    );
    files.extend([
        file("crates/a/tests/fixtures/s/Cargo.toml", &manifest("sample", "")),
        file(
            "crates/a/tests/fixtures/s/src/lib.rs",
            "use a::dep;\npub fn check() {}\n",
        ),
        file(
            "crates/a/tests/inc.rs",
            "#[path = \"fixtures/s/src/lib.rs\"]\nmod sample;\n#[test]\nfn inc() {\n    sample::check();\n}\n",
        ),
    ]);
    check(files, "", ROWS_FIXTURE_PACKAGE_INCLUDED);
}

fn lib7(dir: &str, name: &str, extra: &str) -> Files {
    vec![
        file(&prefixed(dir, "Cargo.toml"), &manifest(name, extra)),
        file(&prefixed(dir, "src/lib.rs"), "pub mod dep;\n"),
        file(
            &prefixed(dir, "src/dep.rs"),
            "pub fn v() -> u32 {\n    7\n}\n",
        ),
    ]
}

fn cargo_test_exit(root: &Path) -> i32 {
    let target = TempDir::new().expect("create target dir");
    Command::new("cargo")
        .args(["test", "--offline", "--workspace", "--no-fail-fast"])
        .env("CARGO_TARGET_DIR", target.path())
        .current_dir(root)
        .output()
        .expect("spawn cargo test")
        .status
        .code()
        .expect("cargo test exit code")
}

fn lost_selection(files: Files, links: &[(&str, &str)], changed: &str, test_file: &str) {
    let repo = committed_with_links(&files, links, "");
    let root = repo.path();
    assert_eq!(cargo_test_exit(root), 0, "cargo test before the break");
    let path = root.join(changed);
    let source = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, source.replace("    7\n", "    8\n")).unwrap();
    assert_eq!(cargo_test_exit(root), 101, "cargo test after the break");
    std::fs::write(&path, source).unwrap();
    assert!(
        affected(root, changed).files.contains(test_file),
        "a change of {changed} must select {test_file}"
    );
    assert_edges_include_main_rule(root);
}

const INC_TEST: &str = "use util::dep::v;\n#[test]\nfn inc() {\n    assert_eq!(v(), 7);\n}\n";

#[test]
fn lost_selection_alias_equals_the_name_of_a_path_dependency_outside_the_members() {
    let alias = "[dependencies]\nutil = { package = \"other\", path = \"../other\" }\n";
    let outside = "[dependencies]\nutil = { path = \"../../vendor/util\" }\n";
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/*"], "", None),
        vec![
            lib7("crates/other", "other", ""),
            lib7("crates/x", "x", alias),
            lib7("crates/y", "y", outside),
            lib7("vendor/util", "util", ""),
        ],
    );
    files.push(file("crates/x/tests/inc.rs", INC_TEST));
    files.push(file(
        "crates/y/src/lib.rs",
        "pub mod dep;\npub use util::dep::v as u;\n",
    ));
    lost_selection(
        files,
        &[],
        "crates/other/src/dep.rs",
        "crates/x/tests/inc.rs",
    );
}

fn fixture_package(name: &str, use_line: &str) -> Files {
    vec![
        file("crates/a/tests/fixtures/s/Cargo.toml", &manifest(name, "")),
        file("crates/a/tests/fixtures/s/src/lib.rs", ""),
        file(
            "crates/a/tests/fixtures/s/h.rs",
            &format!("{use_line}\npub fn check() {{\n    assert_eq!(v(), 7);\n}}\n"),
        ),
        file(
            "crates/a/tests/inc.rs",
            "#[path = \"fixtures/s/h.rs\"]\nmod h;\n#[test]\nfn inc() {\n    h::check();\n}\n",
        ),
    ]
}

#[test]
fn lost_selection_fixture_package_uses_an_alias_of_the_member() {
    let alias = "[dependencies]\nalias = { package = \"b\", path = \"../b\" }\n";
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a", "crates/b"], "", None),
        vec![lib7("crates/a", "a", alias), lib7("crates/b", "b", "")],
    );
    files.extend(fixture_package("sample", "use alias::dep::v;"));
    lost_selection(files, &[], "crates/b/src/dep.rs", "crates/a/tests/inc.rs");
}

#[test]
fn lost_selection_fixture_package_has_the_name_of_the_member() {
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a"], "", None),
        vec![lib7("crates/a", "a", "")],
    );
    files.extend(fixture_package("a", "use a::dep::v;"));
    lost_selection(files, &[], "crates/a/src/dep.rs", "crates/a/tests/inc.rs");
}

#[test]
fn lost_selection_symlinked_member_inside_another_member() {
    let foo = "[dependencies]\nfoo = { path = \"../foo\" }\n";
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a", "crates/foo", "crates/link"], "", None),
        vec![
            lib7("crates/foo", "foo", ""),
            lib7("crates/a", "a", ""),
            lib7("crates/a/vendor/x", "x", foo),
        ],
    );
    files.push(file(
        "crates/a/vendor/x/tests/inc.rs",
        "use foo::dep::v;\n#[test]\nfn inc() {\n    assert_eq!(v(), 7);\n}\n",
    ));
    lost_selection(
        files,
        &[("crates/link", "a/vendor/x")],
        "crates/foo/src/dep.rs",
        "crates/a/vendor/x/tests/inc.rs",
    );
}

fn affected_files_with_cache(
    root: &Path,
    home: &Path,
    changed: &str,
    warm: bool,
) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--task", "test", "--changed", changed]);
    if !warm {
        command.arg("--no-cache");
    }
    let output = command
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("soll JSON");
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_string())
        .collect()
}

#[test]
fn lost_selection_warm_cache_after_a_path_dependency_moves() {
    let dependency = |dir: &str| format!("[dependencies]\nx = {{ path = \"../../{dir}\" }}\n");
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["crates/a", "crates/b"], "", None),
        vec![
            lib7("crates/a", "a", ""),
            lib7("crates/b", "b", &dependency("vend1/x")),
            lib7("vend1/x", "x", ""),
            lib7("vend2/x", "x", ""),
        ],
    );
    files.push(file(
        "crates/b/tests/t.rs",
        "use x::dep::v;\n#[test]\nfn t() {\n    assert_eq!(v(), 7);\n}\n",
    ));
    let repo = committed_with_links(&files, &[], "");
    let root = repo.path();
    let home = TempDir::new().expect("create home dir");
    for path in rust_files(root) {
        affected_files_with_cache(root, home.path(), &path, true);
    }

    let manifest_path = root.join("crates/b/Cargo.toml");
    let moved = manifest("b", &dependency("vend2/x"));
    std::fs::write(&manifest_path, moved).unwrap();
    git(root, &["commit", "-qam", "move the path dependency"]);

    let changed = "vend2/x/src/dep.rs";
    let source = std::fs::read_to_string(root.join(changed)).unwrap();
    assert_eq!(cargo_test_exit(root), 0, "cargo test after the move");
    std::fs::write(root.join(changed), source.replace("    7\n", "    8\n")).unwrap();
    assert_eq!(cargo_test_exit(root), 101, "cargo test after the break");
    std::fs::write(root.join(changed), source).unwrap();

    let cold = affected_files_with_cache(root, home.path(), changed, false);
    assert!(cold.contains("crates/b/tests/t.rs"), "cold run: {cold:?}");
    let warm = affected_files_with_cache(root, home.path(), changed, true);
    assert!(
        warm.is_superset(&cold),
        "warm run {warm:?} lost files of the cold run {cold:?}"
    );
}

const MEMBER_TEST: &str = "use b::dep::v;\n#[test]\nfn inc() {\n    assert_eq!(v(), 7);\n}\n";

fn nextest_lists_with_workspace(root: &Path, expression: &str) {
    let output = Command::new("cargo")
        .args([
            "nextest",
            "list",
            "--offline",
            "--workspace",
            "-E",
            expression,
        ])
        .env("CARGO_TARGET_DIR", root.join("target"))
        .current_dir(root)
        .output()
        .expect("spawn cargo nextest list");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("inc"),
        "cargo nextest list --workspace -E '{expression}' listed no test:\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn soll_root_is_a_member_folder(files: Files) {
    let repo = committed_with_links(&files, &[], "app");
    let root = repo.path().join("app");
    let changed = "b/src/dep.rs";
    assert_eq!(cargo_test_exit(&root), 0, "cargo test before the break");
    let source = std::fs::read_to_string(root.join(changed)).unwrap();
    std::fs::write(root.join(changed), source.replace("    7\n", "    8\n")).unwrap();
    assert_eq!(cargo_test_exit(&root), 101, "cargo test after the break");
    std::fs::write(root.join(changed), source).unwrap();

    let selection = affected(&root, changed);
    assert!(
        selection.files.contains("b/tests/inc.rs"),
        "a change of {changed} must select b/tests/inc.rs: {:?}",
        selection.files
    );
    assert!(
        selection.filters.contains("package(b) & binary(inc)"),
        "filters of a change of {changed}: {:?}",
        selection.filters
    );
    if std::env::var_os("SOLL_REAL_NEXTEST").is_some() {
        for expression in &selection.filters {
            nextest_lists_with_workspace(&root, expression);
        }
    }
}

#[test]
fn lost_filter_soll_root_is_a_member_folder_with_a_path_dependency_below() {
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["app"], "", None),
        vec![
            lib7("app/b", "b", ""),
            lib7("app", "a", "[dependencies]\nb = { path = \"b\" }\n"),
        ],
    );
    files.push(file("app/b/tests/inc.rs", MEMBER_TEST));
    soll_root_is_a_member_folder(files);
}

#[test]
fn lost_filter_soll_root_is_a_member_folder_with_an_explicit_member_below() {
    let mut files = with_manifest(
        "Cargo.toml",
        workspace(&["app", "app/b"], "", None),
        vec![lib7("app/b", "b", ""), lib7("app", "a", "")],
    );
    files.push(file("app/b/tests/inc.rs", MEMBER_TEST));
    soll_root_is_a_member_folder(files);
}

const WS_DEP_B: &str = "[dependencies]\nb.workspace = true\n";

#[rustfmt::skip]
const ROWS_WORKSPACE_TRUE_NO_ROOT_TOML: &[Row] = &[
    ("p/src/dep.rs", "p/src/lib.rs p/tests/it.rs", "package(p); package(p) & binary(it); package(p) & test(/^dep::/)"),
    ("p/src/lib.rs", "p/tests/it.rs", "package(p); package(p) & binary(it)"),
    ("p/tests/it.rs", "", "package(p) & binary(it)"),
    ("r/src/dep.rs", "p/src/lib.rs p/tests/it.rs r/src/lib.rs r/tests/it.rs", "package(p); package(p) & binary(it); package(r); package(r) & binary(it); package(r) & test(/^dep::/)"),
    ("r/src/lib.rs", "p/src/lib.rs p/tests/it.rs r/tests/it.rs", "package(p); package(p) & binary(it); package(r); package(r) & binary(it)"),
    ("r/tests/it.rs", "", "package(r) & binary(it)"),
    ("q/src/dep.rs", "q/src/lib.rs q/tests/it.rs", "package(q); package(q) & binary(it); package(q) & test(/^dep::/)"),
    ("q/src/lib.rs", "q/tests/it.rs", "package(q); package(q) & binary(it)"),
    ("q/tests/it.rs", "", "package(q) & binary(it)"),
];

fn package_with_path_dependency_and_inherited_dependency(prefix: &str) -> Files {
    let mut files = krate(
        &format!("{prefix}p"),
        "p",
        "[dependencies]\nr = { path = \"../r\" }\nq.workspace = true\n",
        &["r", "q"],
    );
    files.extend(krate(&format!("{prefix}r"), "r", "", &[]));
    files.extend(krate(&format!("{prefix}q"), "q", "", &[]));
    files
}

#[test]
fn a_package_without_workspace_and_without_root_manifest_resolves_its_path_dependency() {
    let files = package_with_path_dependency_and_inherited_dependency("");
    check(files, "", ROWS_WORKSPACE_TRUE_NO_ROOT_TOML);
}

#[test]
fn a_manifest_above_the_repository_root_is_not_read() {
    let mut files = package_with_path_dependency_and_inherited_dependency("repo/");
    files.push(file(
        "Cargo.toml",
        "[workspace]\nmembers = [\"repo/p\", \"repo/r\", \"repo/q\"]\n\n[workspace.dependencies]\nq = { path = \"repo/q\" }\n",
    ));
    check(files, "repo", ROWS_WORKSPACE_TRUE_NO_ROOT_TOML);
}

#[test]
fn a_root_workspace_dependency_keeps_the_edge_of_main() {
    let mut files = krate("a", "a", WS_DEP_B, &["b"]);
    files.extend(krate("b", "b", "", &[]));
    let files = with_manifest(
        "Cargo.toml",
        workspace(
            &["a", "b"],
            "[workspace.dependencies]\nb = { path = \"b\" }\n",
            None,
        ),
        vec![files],
    );
    let repo = committed_with_links(&files, &[], "");
    let main = inspect_edges(repo.path(), "a/src/lib.rs", true);
    let head = inspect_edges(repo.path(), "a/src/lib.rs", false);
    let edge = "a/src/lib.rs -> b/src/lib.rs (b::dep)";
    assert!(main.contains(edge), "main edges: {main:?}");
    assert!(head.contains(edge), "head edges: {head:?}");
    assert!(main.is_subset(&head));
}
