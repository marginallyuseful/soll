use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use soll_core::MemoryFs;
use soll_discovery::cargo_selection::{cargo_findings, CargoSelection};

type Files = BTreeMap<String, String>;

fn package(name: &str, version: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n{extra}")
}

fn lock(entries: &[(&str, &str, &[&str])]) -> String {
    let mut text = String::from("version = 4\n");
    for (name, version, deps) in entries {
        text.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        ));
        if !deps.is_empty() {
            let list: Vec<String> = deps.iter().map(|dep| format!("\"{dep}\"")).collect();
            text.push_str(&format!("dependencies = [{}]\n", list.join(", ")));
        }
    }
    text
}

fn workspace(members: &str, extra: &str) -> String {
    format!("[workspace]\nmembers = {members}\nexclude = [\"x\", \"x2\", \"mid\"]\nresolver = \"2\"\n{extra}")
}

fn dependencies(line: &str) -> String {
    format!("[dependencies]\n{line}\n")
}

const X_LINE: &str = "x = { path = \"../x\" }";
const X_F: &str = "x = { path = \"../x\", features = [\"f\"] }";

fn crate_x(version: &str, default: &str) -> Files {
    let mut files = Files::new();
    files.insert(
        format!("{}/Cargo.toml", if version == "2.0.0" { "x2" } else { "x" }),
        package(
            "x",
            version,
            &format!("[features]\nf = []\ndefault = {default}\n"),
        ),
    );
    files
}

fn tree(files: &Files) -> MemoryFs {
    let mut fs = MemoryFs::new();
    for (path, text) in files {
        fs.add_file(&format!("/project/{path}"), text);
        if path.ends_with("Cargo.toml") && !path.starts_with('x') {
            let dir = path.trim_end_matches("Cargo.toml");
            fs.add_file(&format!("/project/{dir}src/lib.rs"), "pub fn f() {}\n");
        }
    }
    fs
}

fn selected(base: &Files, head: &Files) -> BTreeMap<&'static str, bool> {
    let changed: Vec<PathBuf> = base
        .keys()
        .chain(head.keys())
        .filter(|path| base.get(*path) != head.get(*path))
        .map(PathBuf::from)
        .collect();
    let read_base = |path: &Path| base.get(path.to_str().unwrap()).cloned();
    let findings = cargo_findings(Path::new("/project"), &tree(head), &changed, &read_base);
    ["other", "a"]
        .into_iter()
        .map(|name| {
            let dir = PathBuf::from(format!("/project/{name}"));
            let hit = findings.iter().any(|finding| match &finding.selection {
                CargoSelection::All => true,
                CargoSelection::Dirs(dirs) => dirs.contains(&dir),
            });
            (name, hit)
        })
        .collect()
}

fn base_with(a_line: &str, root: String, lock_text: String) -> Files {
    let mut files = crate_x("0.1.0", "[]");
    files.insert("Cargo.toml".into(), root);
    files.insert("Cargo.lock".into(), lock_text);
    files.insert(
        "other/Cargo.toml".into(),
        package("other", "0.1.0", &dependencies(X_LINE)),
    );
    files.insert("a/Cargo.toml".into(), package("a", "0.1.0", a_line));
    files
}

#[test]
fn a_deleted_member_that_turned_the_default_features_on_selects_the_users() {
    let root = workspace(
        "[\"other\", \"a\"]",
        "[workspace.dependencies]\nx = { path = \"x\", default-features = false }\n",
    );
    let mut base = base_with(
        &dependencies("x = { workspace = true, default-features = true }"),
        root,
        lock(&[
            ("a", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    base.insert(
        "x/Cargo.toml".into(),
        package("x", "0.1.0", "[features]\nf = []\ndefault = [\"f\"]\n"),
    );
    base.insert(
        "other/Cargo.toml".into(),
        package("other", "0.1.0", &dependencies("x = { workspace = true }")),
    );
    let mut head = base.clone();
    head.insert(
        "Cargo.toml".into(),
        workspace(
            "[\"other\"]",
            "[workspace.dependencies]\nx = { path = \"x\", default-features = false }\n",
        ),
    );
    head.insert(
        "Cargo.lock".into(),
        lock(&[("other", "0.1.0", &["x"]), ("x", "0.1.0", &[])]),
    );
    head.remove("a/Cargo.toml");
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn a_dropped_optional_dependency_that_a_default_feature_enabled_selects_the_users() {
    let root = workspace("[\"other\", \"a\"]", "");
    let base = base_with(
        &format!(
            "[features]\ndefault = [\"x\"]\n{}",
            dependencies("x = { path = \"../x\", features = [\"f\"], optional = true }")
        ),
        root,
        lock(&[
            ("a", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    let mut head = base.clone();
    head.insert("a/Cargo.toml".into(), package("a", "0.1.0", ""));
    head.insert(
        "Cargo.lock".into(),
        lock(&[
            ("a", "0.1.0", &[]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn a_dropped_feature_entry_that_enabled_an_optional_dependency_selects_the_users() {
    let root = workspace("[\"other\", \"a\"]", "");
    let a_line = |features: &str| {
        format!(
            "{features}{}",
            dependencies("x = { path = \"../x\", features = [\"f\"], optional = true }")
        )
    };
    let base = base_with(
        &a_line("[features]\ndefault = [\"x\"]\n"),
        root,
        lock(&[
            ("a", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    let mut head = base.clone();
    head.insert("a/Cargo.toml".into(), package("a", "0.1.0", &a_line("")));
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn an_excluded_path_package_that_drops_its_line_selects_the_users() {
    let root = workspace("[\"other\", \"a\"]", "");
    let mut base = base_with(
        &dependencies("mid = { path = \"../mid\" }"),
        root,
        lock(&[
            ("a", "0.1.0", &["mid"]),
            ("mid", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    base.insert(
        "mid/Cargo.toml".into(),
        package("mid", "0.1.0", &dependencies(X_F)),
    );
    let mut head = base.clone();
    head.insert("mid/Cargo.toml".into(), package("mid", "0.1.0", ""));
    head.insert(
        "Cargo.lock".into(),
        lock(&[
            ("a", "0.1.0", &["mid"]),
            ("mid", "0.1.0", &[]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn an_excluded_path_package_that_drops_only_a_feature_selects_the_users() {
    let root = workspace("[\"other\", \"a\"]", "");
    let mut base = base_with(
        &dependencies("mid = { path = \"../mid\" }"),
        root,
        lock(&[
            ("a", "0.1.0", &["mid"]),
            ("mid", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    base.insert(
        "mid/Cargo.toml".into(),
        package("mid", "0.1.0", &dependencies(X_F)),
    );
    let mut head = base.clone();
    head.insert(
        "mid/Cargo.toml".into(),
        package("mid", "0.1.0", &dependencies("x = { path = \"../x\" }")),
    );
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn two_versions_of_the_crate_select_the_users_when_one_line_goes() {
    let root = workspace("[\"other\", \"a\", \"b\"]", "");
    let mut base = base_with(
        &dependencies(X_F),
        root,
        lock(&[
            ("a", "0.1.0", &["x 0.1.0"]),
            ("b", "0.1.0", &["x 2.0.0"]),
            ("other", "0.1.0", &["x 0.1.0"]),
            ("x", "0.1.0", &[]),
            ("x", "2.0.0", &[]),
        ]),
    );
    base.extend(crate_x("2.0.0", "[]"));
    base.insert(
        "x2/Cargo.toml".into(),
        package("x", "2.0.0", "[features]\nf = []\n"),
    );
    base.insert(
        "b/Cargo.toml".into(),
        package(
            "b",
            "0.1.0",
            &dependencies("x = { path = \"../x2\", features = [\"f\"] }"),
        ),
    );
    let mut head = base.clone();
    head.insert("a/Cargo.toml".into(), package("a", "0.1.0", ""));
    head.insert(
        "Cargo.lock".into(),
        lock(&[
            ("a", "0.1.0", &[]),
            ("b", "0.1.0", &["x 2.0.0"]),
            ("other", "0.1.0", &["x 0.1.0"]),
            ("x", "0.1.0", &[]),
            ("x", "2.0.0", &[]),
        ]),
    );
    assert!(selected(&base, &head)["other"]);
}

#[test]
fn a_dropped_line_selects_the_users_when_another_member_requests_the_same_features() {
    let root = workspace("[\"other\", \"a\", \"b\"]", "");
    let mut base = base_with(
        &dependencies(X_F),
        root,
        lock(&[
            ("a", "0.1.0", &["x"]),
            ("b", "0.1.0", &["x"]),
            ("other", "0.1.0", &["x"]),
            ("x", "0.1.0", &[]),
        ]),
    );
    base.insert(
        "b/Cargo.toml".into(),
        package("b", "0.1.0", &dependencies(X_F)),
    );
    let mut head = base.clone();
    head.insert(
        "a/Cargo.toml".into(),
        package("a", "0.1.0", &dependencies(X_LINE)),
    );
    let found = selected(&base, &head);
    assert!(found["a"]);
    assert!(found["other"]);
}
