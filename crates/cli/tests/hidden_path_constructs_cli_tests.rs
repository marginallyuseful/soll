//! A lock bump selects the files that a construct hides from the import graph.
//!
//! Each case has a package `a` that reaches `probe` through one construct. The
//! test runs both tasks. A construct that the closure cannot resolve keeps the
//! selection of the whole workspace, which also holds the unrelated package `b`.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";
const PROBE: &str = "#[test]\nfn probe_test() {}\n";
const TESTS: &str = "#[cfg(test)]\nmod t { #[test] fn t() {} }\n";
const PATH_MOD: &str = "#[cfg(test)]\n#[path = \"../../shared/s.rs\"]\nmod s;\n";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Expect {
    /// The probe is selected and the unrelated package `b` is not.
    Narrow,
    /// The probe and the unrelated package `b` are selected, as on main.
    Workspace,
}

struct Case {
    label: &'static str,
    files: Vec<(&'static str, String)>,
    a_dependencies: &'static str,
    a_lock: &'static [&'static str],
    root_package: bool,
    links: Vec<(&'static str, &'static str)>,
    probe: &'static str,
    expect: Expect,
}

fn case(label: &'static str, probe: &'static str, files: Vec<(&'static str, String)>) -> Case {
    Case {
        label,
        files,
        a_dependencies: "",
        a_lock: &["r"],
        root_package: false,
        links: Vec::new(),
        probe,
        expect: Expect::Narrow,
    }
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed");
}

fn write(root: &Path, path: &str, text: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("a parent")).expect("a directory");
    std::fs::write(full, text).expect("a file");
}

fn lock(version: &str, a_lock: &[&str], root_package: bool) -> String {
    let list = |names: &[&str]| {
        let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
        format!("dependencies = [{}]\n", quoted.join(", "))
    };
    let root = if root_package {
        "\n[[package]]\nname = \"top\"\nversion = \"0.1.0\"\n"
    } else {
        ""
    };
    format!(
        "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n{}\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"k\"\nversion = \"0.1.0\"\n{}\n[[package]]\nname = \"r\"\nversion = \"{version}\"\nsource = \"{REGISTRY}\"\nchecksum = \"r{version}\"\n{root}",
        list(a_lock),
        list(&["r"]),
    )
}

fn manifest(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{dependencies}"
    )
}

fn build(case: &Case, bump: bool) -> TempDir {
    let repository = tempfile::tempdir().expect("a temporary directory");
    let root = repository.path();
    git(root, &["init", "-q"]);
    let top = if case.root_package {
        format!(
            "{}\n[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            "[workspace]\nmembers = [\"a\", \"b\", \"k\"]\nresolver = \"2\"\n"
        )
    } else {
        "[workspace]\nmembers = [\"a\", \"b\", \"k\"]\nresolver = \"2\"\n".to_string()
    };
    write(root, "Cargo.toml", &top);
    if case.root_package {
        write(root, "src/lib.rs", TESTS);
    }
    write(
        root,
        "Cargo.lock",
        &lock("1.0.0", case.a_lock, case.root_package),
    );
    let dependencies = format!("[dependencies]\nr = \"1\"\n{}", case.a_dependencies);
    write(root, "a/Cargo.toml", &manifest("a", &dependencies));
    write(root, "b/Cargo.toml", &manifest("b", ""));
    write(root, "b/src/lib.rs", TESTS);
    write(
        root,
        "k/Cargo.toml",
        &manifest("k", "[dependencies]\nr = \"1\"\n"),
    );
    write(root, "k/src/lib.rs", TESTS);
    for (path, text) in &case.files {
        write(root, path, text);
    }
    #[cfg(unix)]
    for (link, target) in &case.links {
        std::os::unix::fs::symlink(target, root.join(link)).expect("a link");
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    if bump {
        write(
            root,
            "Cargo.lock",
            &lock("1.0.1", case.a_lock, case.root_package),
        );
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change", "--allow-empty"]);
    repository
}

fn selected(repository: &TempDir, task: Option<&str>) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
        .args(["--base", "HEAD~1", "--no-cache"])
        .current_dir(repository.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("not JSON: {error}\nstdout: {stdout}"));
    json["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

fn failures_of(cases: &[Case]) -> Vec<String> {
    let mut failures = Vec::new();
    for case in cases {
        let repository = build(case, true);
        for task in [Some("test"), None] {
            let files = selected(&repository, task);
            let label = format!("{} task={task:?}", case.label);
            if !files.contains(case.probe) {
                failures.push(format!("{label}: {} not selected: {files:?}", case.probe));
            }
            let b = files.contains("b/src/lib.rs");
            if (case.expect == Expect::Narrow) == b {
                failures.push(format!("{label}: b/src/lib.rs selected is {b}: {files:?}"));
            }
        }
    }
    failures
}

fn assert_no_failures(cases: &[Case]) {
    let failures = failures_of(cases);
    assert!(
        failures.is_empty(),
        "{} rows failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn lib(text: &str) -> (&'static str, String) {
    ("a/src/lib.rs", text.to_string())
}

fn shared() -> (&'static str, String) {
    ("shared/s.rs", PROBE.to_string())
}

#[test]
fn a_path_module_inside_a_macro_is_selected() {
    let cfg_if = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        #[path = \"../../shared/s.rs\"]\n        mod s;\n    }\n}\n";
    let rules = "macro_rules! m { () => { #[path = \"../../shared/s.rs\"] mod s; } }\nm!();\n";
    let other =
        "my_mods! {\n    #[cfg(test)]\n    #[path = \"../../shared/s.rs\"]\n    mod s;\n}\n";
    let attr = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        #[cfg_attr(test, path = \"../../shared/s.rs\")]\n        mod s;\n    }\n}\n";
    let nested = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        #[path = \"../../shared/s.rs\"]\n        mod s;\n    }\n}\n";
    let child = ("shared/child.rs", PROBE.to_string());
    assert_no_failures(&[
        case(
            "cfg_if path module",
            "shared/s.rs",
            vec![lib(cfg_if), shared()],
        ),
        case(
            "macro_rules path module",
            "shared/s.rs",
            vec![lib(rules), shared()],
        ),
        case(
            "other macro path module",
            "shared/s.rs",
            vec![lib(other), shared()],
        ),
        case(
            "cfg_attr path in a macro",
            "shared/s.rs",
            vec![lib(attr), shared()],
        ),
        case(
            "child module of a macro path module",
            "shared/child.rs",
            vec![
                lib(nested),
                ("shared/s.rs", "mod child;\n".to_string()),
                child,
            ],
        ),
    ]);
}

#[test]
fn a_path_module_outside_a_macro_is_selected() {
    let inline =
        "#[cfg(test)]\nmod outer {\n    #[path = \"../../../shared/s.rs\"]\n    mod s;\n}\n";
    let attr = "#[cfg_attr(test, path = \"../../shared/s.rs\")]\nmod s;\n";
    assert_no_failures(&[
        case("path module", "shared/s.rs", vec![lib(PATH_MOD), shared()]),
        case(
            "path module in a nested module",
            "shared/s.rs",
            vec![
                lib(inline),
                shared(),
                ("a/src/outer/keep.rs", String::new()),
            ],
        ),
        case(
            "cfg_attr path module",
            "shared/s.rs",
            vec![lib(attr), ("a/src/s.rs", String::new()), shared()],
        ),
    ]);
}

#[test]
fn a_literal_include_is_selected() {
    let call = |text: &str| format!("#[cfg(test)]\nmod s {{ {text} }}\n");
    let manifest_dir =
        call("include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../shared/s.rs\"));");
    let plain = call("include!(\"../../shared/s.rs\");");
    let text = "pub const S: &str = include_str!(\"../../shared/s.rs\");\n";
    let bytes = "pub const S: &[u8] = include_bytes!(\"../../shared/s.rs\");\n";
    let rules = "macro_rules! m { () => { include!(\"../../shared/s.rs\"); } }\nm!();\n";
    let wrapped = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        include!(\"../../shared/s.rs\");\n    }\n}\n";
    assert_no_failures(&[
        case(
            "include with CARGO_MANIFEST_DIR",
            "shared/s.rs",
            vec![lib(&manifest_dir), shared()],
        ),
        case(
            "include with a literal",
            "shared/s.rs",
            vec![lib(&plain), shared()],
        ),
        case("include_str", "shared/s.rs", vec![lib(text), shared()]),
        case("include_bytes", "shared/s.rs", vec![lib(bytes), shared()]),
        case(
            "include in macro_rules",
            "shared/s.rs",
            vec![lib(rules), shared()],
        ),
        case(
            "include in cfg_if",
            "shared/s.rs",
            vec![lib(wrapped), shared()],
        ),
    ]);
}

#[test]
fn an_include_with_an_unknown_argument_keeps_the_selection_of_main() {
    let env = "#[cfg(test)]\nmod s { include!(env!(\"SHARED_RS\")); }\n";
    let called = "#[cfg(test)]\nmod s { include!(shared_file()); }\n";
    let wrapped = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        include!(env!(\"SHARED_RS\"));\n    }\n}\n";
    let build_rs = ("a/build.rs", "fn main() {}\n".to_string());
    let mut cases = vec![
        case(
            "include of env",
            "shared/s.rs",
            vec![lib(env), shared(), build_rs.clone()],
        ),
        case(
            "include of a call",
            "shared/s.rs",
            vec![lib(called), shared()],
        ),
        case(
            "include of env in cfg_if",
            "shared/s.rs",
            vec![lib(wrapped), shared()],
        ),
    ];
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    assert_no_failures(&cases);
}

#[test]
fn an_include_of_a_generated_file_stays_narrow() {
    let out = "#[cfg(test)]\nmod s { include!(concat!(env!(\"OUT_DIR\"), \"/gen.rs\")); }\n";
    let build_rs = ("a/build.rs", "fn main() {}\n".to_string());
    let mut generated = case(
        "include of OUT_DIR",
        "a/src/lib.rs",
        vec![lib(out), build_rs],
    );
    generated.expect = Expect::Narrow;
    assert_no_failures(&[generated]);
}

#[test]
fn a_path_into_a_dependency_folder_is_selected() {
    let into = "#[cfg(test)]\n#[path = \"../../b/testutil/s.rs\"]\nmod s;\n";
    let in_macro = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        #[path = \"../../b/testutil/s.rs\"]\n        mod s;\n    }\n}\n";
    let include = "#[cfg(test)]\nmod s { include!(\"../../b/testutil/s.rs\"); }\n";
    let util = ("b/testutil/s.rs", PROBE.to_string());
    let mut prod = case(
        "path into a path dependency",
        "b/testutil/s.rs",
        vec![lib(into), util.clone()],
    );
    prod.a_dependencies = "b = { path = \"../b\" }\n";
    prod.a_lock = &["b", "r"];
    let mut dev = case(
        "path into a dev dependency",
        "b/testutil/s.rs",
        vec![lib(into), util.clone()],
    );
    dev.a_dependencies = "\n[dev-dependencies]\nb = { path = \"../b\" }\n";
    dev.a_lock = &["b", "r"];
    let mut wrapped = case(
        "macro path into a path dependency",
        "b/testutil/s.rs",
        vec![lib(in_macro), util.clone()],
    );
    wrapped.a_dependencies = "b = { path = \"../b\" }\n";
    wrapped.a_lock = &["b", "r"];
    let mut included = case(
        "include into a path dependency",
        "b/testutil/s.rs",
        vec![lib(include), util],
    );
    included.a_dependencies = "b = { path = \"../b\" }\n";
    included.a_lock = &["b", "r"];
    let mut cases = vec![prod, dev, wrapped, included];
    for case in &mut cases {
        // `b` is a dependency of `a`, so main selects it as well.
        case.expect = Expect::Workspace;
    }
    let failures: Vec<String> = failures_of(&cases)
        .into_iter()
        .filter(|failure| !failure.contains("b/src/lib.rs selected is"))
        .collect();
    assert!(
        failures.is_empty(),
        "{} rows failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn a_path_when_the_root_package_is_a_dependency_is_selected() {
    let mut root = case(
        "root package as a dependency",
        "shared/s.rs",
        vec![lib(PATH_MOD), shared()],
    );
    root.a_dependencies = "top = { path = \"..\" }\n";
    root.a_lock = &["r", "top"];
    root.root_package = true;
    let failures: Vec<String> = failures_of(&[root])
        .into_iter()
        .filter(|failure| !failure.contains("b/src/lib.rs selected is"))
        .collect();
    assert!(
        failures.is_empty(),
        "{} rows failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_folder_or_file_is_selected() {
    let itest = ("itests/i.rs", PROBE.to_string());
    let mut folder = case(
        "tests folder is a link",
        "itests/i.rs",
        vec![lib(""), itest.clone()],
    );
    folder.links = vec![("a/tests", "../itests")];
    let mut file = case(
        "a source file is a link",
        "shared/s.rs",
        vec![lib("#[cfg(test)]\nmod s;\n"), shared()],
    );
    file.links = vec![("a/src/s.rs", "../../shared/s.rs")];
    let mut inside = case(
        "a link inside the package",
        "a/real/i.rs",
        vec![lib(""), ("a/real/i.rs", PROBE.to_string())],
    );
    inside.links = vec![("a/tests", "real")];
    assert_no_failures(&[folder, file, inside]);
}
