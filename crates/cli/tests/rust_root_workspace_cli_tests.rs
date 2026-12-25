use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const ROOT_PACKAGE: &str =
    "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const ROOT_LIB: (&str, &str) = (
    "src/lib.rs",
    "mod dep;\n\npub fn run() -> u32 {\n    dep::value()\n}\n",
);
const ROOT_DEP: (&str, &str) = ("src/dep.rs", "pub fn value() -> u32 {\n    1\n}\n");
const ROOT_TEST: (&str, &str) = (
    "tests/it.rs",
    "use rootpkg::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 1);\n}\n",
);

const ALPHA_MANIFEST: (&str, &str) = (
    "crates/alpha/Cargo.toml",
    "[package]\nname = \"alpha\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);
const ALPHA_LIB: (&str, &str) = (
    "crates/alpha/src/lib.rs",
    "mod inner;\n\npub fn run() -> u32 {\n    inner::value()\n}\n",
);
const ALPHA_INNER: (&str, &str) = (
    "crates/alpha/src/inner.rs",
    "pub fn value() -> u32 {\n    2\n}\n",
);
const ALPHA_TEST: (&str, &str) = (
    "crates/alpha/tests/a.rs",
    "use alpha::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 2);\n}\n",
);

const BETA_MANIFEST: (&str, &str) = (
    "crates/beta/Cargo.toml",
    "[package]\nname = \"beta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nrootpkg = { path = \"../..\" }\n",
);
const BETA_LIB: (&str, &str) = (
    "crates/beta/src/lib.rs",
    "use rootpkg::run as root_run;\n\npub fn run() -> u32 {\n    root_run() + 1\n}\n",
);
const BETA_TEST: (&str, &str) = (
    "crates/beta/tests/b.rs",
    "use beta::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 2);\n}\n",
);

const STANDALONE_MANIFEST: (&str, &str) = (
    "tools/standalone/Cargo.toml",
    "[package]\nname = \"standalone\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
);
const STANDALONE_LIB: (&str, &str) = (
    "tools/standalone/src/lib.rs",
    "mod helper;\n\npub fn run() -> u32 {\n    helper::value()\n}\n",
);
const STANDALONE_HELPER: (&str, &str) = (
    "tools/standalone/src/helper.rs",
    "pub fn value() -> u32 {\n    4\n}\n",
);

fn root_manifest(workspace: &str) -> (String, String) {
    (
        "Cargo.toml".to_string(),
        format!("{ROOT_PACKAGE}\n{workspace}"),
    )
}

fn explicit_members() -> Vec<(String, String)> {
    let (path, content) =
        root_manifest("[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n");
    with_files(
        vec![(path, content)],
        &[
            ROOT_LIB,
            ROOT_DEP,
            ROOT_TEST,
            ALPHA_MANIFEST,
            ALPHA_LIB,
            ALPHA_INNER,
            ALPHA_TEST,
            BETA_MANIFEST,
            BETA_LIB,
            BETA_TEST,
        ],
    )
}

fn with_files(mut files: Vec<(String, String)>, more: &[(&str, &str)]) -> Vec<(String, String)> {
    files.extend(
        more.iter()
            .map(|(path, content)| (path.to_string(), content.to_string())),
    );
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

fn soll(root: &Path, args: &[&str]) -> serde_json::Value {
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

fn selection(root: &Path, changed: &str) -> BTreeSet<String> {
    soll(root, &["affected", "--changed", changed])["data"]["files"]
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

fn module_edges(root: &Path, from: &str) -> Vec<(String, String)> {
    soll(root, &["inspect", from])["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|edge| edge["from"] == from)
        .map(|edge| {
            (
                edge["to"].as_str().unwrap_or_default().to_string(),
                edge["kind"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn paths(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|path| path.to_string()).collect()
}

fn assert_resolves(root: &Path, from: &str, to: &str) {
    let edges = module_edges(root, from);
    assert!(
        edges
            .iter()
            .any(|(target, kind)| target == to && kind != "Unresolved"),
        "{from} must resolve an edge to {to}, got {edges:?}"
    );
}

const ROOT_AND_BETA_SELECTION: [&str; 5] = [
    "src/dep.rs",
    "src/lib.rs",
    "tests/it.rs",
    "crates/beta/src/lib.rs",
    "crates/beta/tests/b.rs",
];

#[test]
fn rust_root_workspace_mod_in_the_root_lib_resolves_to_the_module_file() {
    let repo = committed(&explicit_members());

    assert_resolves(repo.path(), "src/lib.rs", "src/dep.rs");
}

#[test]
fn rust_root_workspace_change_of_a_root_module_selects_the_root_tests_and_the_dependent_member() {
    let repo = committed(&explicit_members());

    let selected = selection(repo.path(), "src/dep.rs");

    assert_eq!(selected, paths(&ROOT_AND_BETA_SELECTION));
}

#[test]
fn rust_root_workspace_change_in_a_member_keeps_the_selection_of_the_member() {
    let repo = committed(&explicit_members());

    assert_resolves(
        repo.path(),
        "crates/alpha/src/lib.rs",
        "crates/alpha/src/inner.rs",
    );
    let selected = selection(repo.path(), "crates/alpha/src/inner.rs");

    assert_eq!(
        selected,
        paths(&[
            "crates/alpha/src/inner.rs",
            "crates/alpha/src/lib.rs",
            "crates/alpha/tests/a.rs",
        ])
    );
}

#[test]
fn rust_root_workspace_change_in_a_dependent_member_does_not_select_the_root_package() {
    let repo = committed(&explicit_members());

    let selected = selection(repo.path(), "crates/beta/src/lib.rs");

    assert_eq!(
        selected,
        paths(&["crates/beta/src/lib.rs", "crates/beta/tests/b.rs"])
    );
}

#[test]
fn rust_root_workspace_glob_members_keep_the_root_package() {
    let (path, content) = root_manifest("[workspace]\nmembers = [\"crates/*\"]\n");
    let files = with_files(
        vec![(path, content)],
        &[
            ROOT_LIB,
            ROOT_DEP,
            ROOT_TEST,
            ALPHA_MANIFEST,
            ALPHA_LIB,
            ALPHA_INNER,
            ALPHA_TEST,
            BETA_MANIFEST,
            BETA_LIB,
            BETA_TEST,
        ],
    );
    let repo = committed(&files);

    assert_eq!(
        selection(repo.path(), "src/dep.rs"),
        paths(&ROOT_AND_BETA_SELECTION)
    );
    assert_eq!(
        selection(repo.path(), "crates/alpha/src/inner.rs"),
        paths(&[
            "crates/alpha/src/inner.rs",
            "crates/alpha/src/lib.rs",
            "crates/alpha/tests/a.rs",
        ])
    );
}

#[test]
fn rust_root_workspace_members_that_name_the_root_as_a_dot_keep_one_root_package() {
    let (path, content) =
        root_manifest("[workspace]\nmembers = [\".\", \"crates/alpha\", \"crates/beta\"]\n");
    let files = with_files(
        vec![(path, content)],
        &[
            ROOT_LIB,
            ROOT_DEP,
            ROOT_TEST,
            ALPHA_MANIFEST,
            ALPHA_LIB,
            ALPHA_INNER,
            ALPHA_TEST,
            BETA_MANIFEST,
            BETA_LIB,
            BETA_TEST,
        ],
    );
    let repo = committed(&files);

    assert_eq!(
        selection(repo.path(), "src/dep.rs"),
        paths(&ROOT_AND_BETA_SELECTION)
    );
    assert_eq!(
        selection(repo.path(), "crates/alpha/src/inner.rs"),
        paths(&[
            "crates/alpha/src/inner.rs",
            "crates/alpha/src/lib.rs",
            "crates/alpha/tests/a.rs",
        ])
    );
}

#[test]
fn rust_root_workspace_with_exclude_selects_the_root_tests_and_resolves_the_excluded_crate_on_its_own(
) {
    let (path, content) = root_manifest(
        "[workspace]\nmembers = [\"crates/alpha\"]\nexclude = [\"tools/standalone\"]\n",
    );
    let files = with_files(
        vec![(path, content)],
        &[
            ROOT_LIB,
            ROOT_DEP,
            ROOT_TEST,
            ALPHA_MANIFEST,
            ALPHA_LIB,
            ALPHA_INNER,
            ALPHA_TEST,
            STANDALONE_MANIFEST,
            STANDALONE_LIB,
            STANDALONE_HELPER,
        ],
    );
    let repo = committed(&files);

    assert_eq!(
        selection(repo.path(), "src/dep.rs"),
        paths(&["src/dep.rs", "src/lib.rs", "tests/it.rs"])
    );
    assert_eq!(
        selection(repo.path(), "tools/standalone/src/helper.rs"),
        paths(&[
            "tools/standalone/src/helper.rs",
            "tools/standalone/src/lib.rs"
        ])
    );
}

#[test]
fn rust_root_workspace_without_a_root_package_selects_only_inside_the_members() {
    let files = with_files(
        vec![(
            "Cargo.toml".to_string(),
            "[workspace]\nmembers = [\"crates/alpha\"]\n".to_string(),
        )],
        &[
            ALPHA_MANIFEST,
            ALPHA_LIB,
            ALPHA_INNER,
            ALPHA_TEST,
            ("src/loose.rs", "pub fn loose() {}\n"),
        ],
    );
    let repo = committed(&files);

    assert_eq!(
        selection(repo.path(), "crates/alpha/src/inner.rs"),
        paths(&[
            "crates/alpha/src/inner.rs",
            "crates/alpha/src/lib.rs",
            "crates/alpha/tests/a.rs",
        ])
    );
    assert_eq!(
        selection(repo.path(), "src/loose.rs"),
        paths(&["src/loose.rs"])
    );
}
