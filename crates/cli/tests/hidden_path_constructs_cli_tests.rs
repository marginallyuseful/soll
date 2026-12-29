//! A lock bump selects the files that a construct hides from the import graph.
//!
//! Each case has a package `a` that reaches `probe` through one construct. The
//! test runs both tasks. A construct outside the closed list of proven forms
//! keeps the selection of the whole workspace, which also holds the unrelated
//! package `b`. The change of each case also bumps `q`, which only the unrelated
//! member `u` requests, so a fallback of the whole workspace cannot hide a loss
//! of the narrow rows. The reason of the deopt names the fallback.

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
    b_lock: &'static [&'static str],
    with_c: bool,
    root_package: bool,
    links: Vec<(&'static str, &'static str)>,
    members: &'static str,
    root_extra: &'static str,
    probe: &'static str,
    expect: Expect,
}

fn case(label: &'static str, probe: &'static str, files: Vec<(&'static str, String)>) -> Case {
    Case {
        label,
        files,
        a_dependencies: "",
        a_lock: &["r"],
        b_lock: &[],
        with_c: false,
        root_package: false,
        links: Vec::new(),
        members: "[\"a\", \"b\", \"k\", \"u\"]",
        root_extra: "",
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

fn lock(version: &str, case: &Case) -> String {
    let list = |names: &[&str]| {
        let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
        if quoted.is_empty() {
            String::new()
        } else {
            format!("dependencies = [{}]\n", quoted.join(", "))
        }
    };
    let package = |name: &str, dependencies: String| {
        format!("\n[[package]]\nname = \"{name}\"\nversion = \"0.1.0\"\n{dependencies}")
    };
    let registry = |name: &str| {
        format!("\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"{REGISTRY}\"\nchecksum = \"{name}{version}\"\n")
    };
    let mut text = "version = 3\n".to_string();
    text += &package("a", list(case.a_lock));
    text += &package("b", list(case.b_lock));
    if case.with_c {
        text += &package("c", String::new());
    }
    text += &package("k", list(&["r"]));
    text += &registry("q");
    text += &registry("r");
    text += &package("u", list(&["q"]));
    if case.root_package {
        text += &package("top", String::new());
    }
    text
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
    let workspace = format!(
        "[workspace]\nmembers = {}\nresolver = \"2\"\n{}",
        case.members, case.root_extra
    );
    let top = if case.root_package {
        format!("{workspace}\n[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n")
    } else {
        workspace
    };
    write(root, "Cargo.toml", &top);
    if case.root_package {
        write(root, "src/lib.rs", TESTS);
    }
    write(root, "Cargo.lock", &lock("1.0.0", case));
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
    write(
        root,
        "u/Cargo.toml",
        &manifest("u", "[dependencies]\nq = \"1\"\n"),
    );
    write(root, "u/src/lib.rs", TESTS);
    for (path, text) in &case.files {
        write(root, path, text);
    }
    #[cfg(unix)]
    for (link, target) in &case.links {
        std::fs::create_dir_all(root.join(link).parent().expect("a parent")).expect("a folder");
        std::os::unix::fs::symlink(target, root.join(link)).expect("a link");
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    if bump {
        write(root, "Cargo.lock", &lock("1.0.1", case));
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
            if !files.contains("u/src/lib.rs") {
                failures.push(format!("{label}: u/src/lib.rs not selected: {files:?}"));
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
    let mut cases = vec![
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
    ];
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    assert_no_failures(&cases);
}

#[test]
fn a_path_in_a_macro_keeps_the_selection_of_main() {
    let literal = "macro_rules! m { ($p:literal) => { #[cfg(test)] #[path = $p] mod s; } }\nm!(\"../../shared/s.rs\");\n";
    let nested = "mod x {\n    cfg_if::cfg_if! {\n        if #[cfg(test)] {\n            #[path = \"../../../shared/s.rs\"]\n            mod s;\n        }\n    }\n}\n";
    let inline = "cfg_if::cfg_if! {\n    if #[cfg(test)] {\n        #[path = \"../../shared\"]\n        mod x { mod s; }\n    }\n}\n";
    let dependency = "#[cfg(test)]\nb::m!(\"../../shared/s.rs\");\n";
    let defined = "#[macro_export]\nmacro_rules! m { ($p:literal) => { #[path = $p] mod s; } }\n";
    let mut from_dependency = case(
        "macro of a dependency with a path parameter",
        "shared/s.rs",
        vec![
            lib(dependency),
            ("b/src/lib.rs", defined.to_string()),
            shared(),
        ],
    );
    from_dependency.a_dependencies = "b = { path = \"../b\" }\n";
    from_dependency.a_lock = &["b", "r"];
    let mut cases = vec![
        case(
            "literal parameter as a path",
            "shared/s.rs",
            vec![lib(literal), shared()],
        ),
        case(
            "path in a macro inside a module",
            "shared/s.rs",
            vec![lib(nested), shared(), ("a/src/x/keep.rs", String::new())],
        ),
        case(
            "path module with a child in a macro",
            "shared/s.rs",
            vec![lib(inline), shared()],
        ),
        from_dependency,
    ];
    for case in &mut cases {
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
fn a_path_module_outside_a_macro_is_selected() {
    let inline =
        "#[cfg(test)]\nmod outer {\n    #[path = \"../../../shared/s.rs\"]\n    mod s;\n}\n";
    let attr = "#[cfg_attr(test, path = \"../../shared/s.rs\")]\nmod s;\n";
    // The folder of an inline module is outside the proven forms.
    let mut nested = case(
        "path module in a nested module",
        "shared/s.rs",
        vec![
            lib(inline),
            shared(),
            ("a/src/outer/keep.rs", String::new()),
        ],
    );
    nested.expect = Expect::Workspace;
    assert_no_failures(&[
        case("path module", "shared/s.rs", vec![lib(PATH_MOD), shared()]),
        nested,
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
fn a_path_that_crosses_a_symlink_keeps_the_selection_of_main() {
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
    let mut chain = case(
        "a chain of links",
        "t2/y.rs",
        vec![
            lib(""),
            ("t1/i.rs", "#[path = \"more/y.rs\"]\nmod y;\n".to_string()),
            ("t2/y.rs", PROBE.to_string()),
        ],
    );
    chain.links = vec![("a/tests", "../t1"), ("t1/more", "../t2")];
    let mut target = case(
        "a link below a target folder",
        "common_real/mod.rs",
        vec![
            lib(""),
            ("itests/i.rs", "mod common;\n".to_string()),
            ("common_real/mod.rs", PROBE.to_string()),
        ],
    );
    target.a_dependencies = "\n[[test]]\nname = \"i\"\npath = \"../itests/i.rs\"\n";
    target.links = vec![("itests/common", "../common_real")];
    let through = "#[cfg(test)]\n#[path = \"../../lnk/s.rs\"]\nmod s;\n";
    let mut outside = case(
        "a path through a link folder",
        "real/s.rs",
        vec![lib(through), ("real/s.rs", PROBE.to_string())],
    );
    outside.links = vec![("lnk", "real")];
    let mut linked_file = case("a test file is a link", "itests/i.rs", vec![lib(""), itest]);
    linked_file.links = vec![("a/tests/i.rs", "../../itests/i.rs")];
    let mut cases = vec![folder, file, inside, chain, target, outside, linked_file];
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    assert_no_failures(&cases);
}

#[test]
fn the_reason_names_the_fallback() {
    let literal =
        "macro_rules! m { ($p:literal) => { #[path = $p] mod s; } }\nm!(\"../../shared/s.rs\");\n";
    let repository = build(
        &case("reason", "shared/s.rs", vec![lib(literal), shared()]),
        true,
    );
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--task",
            "test",
            "--base",
            "HEAD~1",
            "--no-cache",
        ])
        .current_dir(repository.path())
        .output()
        .expect("spawn soll binary");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    let reasons: Vec<&str> = json["data"]["deopts"]
        .as_array()
        .expect("deopts")
        .iter()
        .filter_map(|deopt| deopt["reason"].as_str())
        .collect();
    assert!(
        reasons
            .iter()
            .any(|reason| reason.contains("selection of main applies")),
        "reasons: {reasons:?}"
    );
}

const MACRO_DEFINITION: &str =
    "#[macro_export]\nmacro_rules! m { ($p:literal) => { #[path = $p] mod s; } }\n";
const MACRO_CALL: &str = "#[cfg(test)]\nb::m!(\"../../shared/s.rs\");\n";

/// Cases where `a` uses a macro of a dependency. Main selects `b`, so only the probe counts.
fn assert_dependency_cases(mut cases: Vec<Case>) {
    for case in &mut cases {
        case.a_dependencies = "b = { path = \"../b\" }\n";
        case.a_lock = &["b", "r"];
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

// Item 1: the macro is in a dependency of a dependency.
#[test]
fn a_macro_of_an_indirect_dependency_keeps_the_selection_of_main() {
    let mut indirect = case(
        "macro in c, re-exported by b",
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            ("b/src/lib.rs", "pub use c::m;\n".to_string()),
            (
                "b/Cargo.toml",
                manifest("b", "[dependencies]\nc = { path = \"../c\" }\n"),
            ),
            ("c/Cargo.toml", manifest("c", "")),
            ("c/src/lib.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    indirect.b_lock = &["c"];
    indirect.with_c = true;
    assert_dependency_cases(vec![indirect]);
}

// Item 2: the macro of a dependency is in a file outside the folder of the dependency.
#[test]
fn a_macro_outside_the_dependency_folder_keeps_the_selection_of_main() {
    let library = case(
        "lib path outside the dependency folder",
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            (
                "b/Cargo.toml",
                manifest("b", "[lib]\npath = \"../blib/lib.rs\"\n"),
            ),
            ("blib/lib.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    let module = case(
        "macro module by a path outside the dependency folder",
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            (
                "b/src/lib.rs",
                "#[macro_use]\n#[path = \"../../blib/mac.rs\"]\nmod mac;\n".to_string(),
            ),
            ("blib/mac.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    assert_dependency_cases(vec![library, module]);
}

// Item 3: a Cargo target root crosses a link.
#[cfg(unix)]
#[test]
fn a_target_root_through_a_link_keeps_the_selection_of_main() {
    let mut test_root = case(
        "test target through a link folder",
        "real/i.rs",
        vec![lib(""), ("real/i.rs", PROBE.to_string())],
    );
    test_root.a_dependencies = "\n[[test]]\nname = \"i\"\npath = \"../lnk/i.rs\"\n";
    test_root.links = vec![("lnk", "real")];
    let mut lib_root = case(
        "lib target through a link folder",
        "real/sub.rs",
        vec![
            ("real/lib.rs", "mod sub;\n".to_string()),
            ("real/sub.rs", PROBE.to_string()),
        ],
    );
    lib_root.a_dependencies = "\n[lib]\npath = \"../lnk/lib.rs\"\n";
    lib_root.links = vec![("lnk", "real")];
    let mut dependency_root = case(
        "lib target of a dependency through a link folder",
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            (
                "b/Cargo.toml",
                manifest("b", "[lib]\npath = \"../lnk/lib.rs\"\n"),
            ),
            ("real/lib.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    dependency_root.links = vec![("lnk", "real")];
    dependency_root.a_dependencies = "b = { path = \"../b\" }\n";
    dependency_root.a_lock = &["b", "r"];
    let mut cases = vec![test_root, lib_root, dependency_root];
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    // Main selects `b` as a dependency of `a` in the last row.
    let failures: Vec<String> = failures_of(&cases)
        .into_iter()
        .filter(|failure| !failure.contains("dependency through") || !failure.contains("b/src"))
        .collect();
    assert!(
        failures.is_empty(),
        "{} rows failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// Item 4: an inline module with a path has a macro call in its body.
#[test]
fn a_macro_in_a_path_module_keeps_the_selection_of_main() {
    let forward = "macro_rules! w { ($($i:item)*) => { $($i)* } }\n";
    let wrapped =
        format!("{forward}#[path = \"../../shared\"]\nmod x {{ w! {{ #[cfg(test)] mod s; }} }}\n");
    let nested = format!(
        "{forward}#[path = \"../../shared\"]\nmod x {{ mod y {{ w! {{ #[cfg(test)] mod s; }} }} }}\n"
    );
    let mut cases = vec![
        case(
            "macro in the body of a path module",
            "shared/s.rs",
            vec![lib(&wrapped), shared()],
        ),
        case(
            "macro in a module below a path module",
            "shared/s.rs",
            vec![lib(&nested), ("shared/y/s.rs", PROBE.to_string())],
        ),
    ];
    cases[1].probe = "shared/y/s.rs";
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    let plain = "#[path = \"../../shared\"]\nmod x { #[cfg(test)] mod s; }\n";
    cases.push(case(
        "control without a macro",
        "shared/s.rs",
        vec![lib(plain), shared()],
    ));
    assert_no_failures(&cases);
}

// Item 5: a cfg_attr path on an inline module.
#[test]
fn a_cfg_attr_path_on_an_inline_module_keeps_the_selection_of_main() {
    let inline = "#[cfg_attr(all(), path = \"../../shared\")]\nmod x { #[cfg(test)] mod s; }\n";
    let mut cases = vec![case(
        "cfg_attr path on an inline module",
        "shared/s.rs",
        vec![lib(inline), shared()],
    )];
    cases[0].expect = Expect::Workspace;
    assert_no_failures(&cases);
}

// Item 6: an attribute that a macro builds from fragments.
#[test]
fn an_attribute_built_from_fragments_keeps_the_selection_of_main() {
    let name = "macro_rules! m { ($a:ident, $p:literal) => { #[cfg(test)] #[$a = $p] mod s; } }\nm!(path, \"../../shared/s.rs\");\n";
    let comment = "macro_rules! m { ($p:literal) => { #[cfg(test)] #[path /* c */ = $p] mod s; } }\nm!(\"../../shared/s.rs\");\n";
    let mut cases = vec![
        case(
            "attribute name from a fragment",
            "shared/s.rs",
            vec![lib(name), shared()],
        ),
        case(
            "comment between path and equals",
            "shared/s.rs",
            vec![lib(comment), shared()],
        ),
    ];
    for case in &mut cases {
        case.expect = Expect::Workspace;
    }
    assert_no_failures(&cases);
}

// The common forwarding of attributes is not a rule of its own. A literal path at
// the call site is caught, and a call without a path stays narrow.
#[test]
fn a_forwarded_attribute_is_caught_by_its_call_site() {
    let definition =
        "macro_rules! m { ($(#[$meta:meta])* $name:ident) => { $(#[$meta])* mod $name { } } }\n";
    let with_path =
        format!("{definition}m! {{ #[cfg(test)] #[path = \"../../shared/s.rs\"] s }}\n");
    let without = format!("{definition}m! {{ #[cfg(test)] #[allow(dead_code)] s }}\n");
    let mut caught = case(
        "forwarded attribute with a literal path",
        "shared/s.rs",
        vec![lib(&with_path), shared()],
    );
    caught.expect = Expect::Workspace;
    let narrow = case(
        "forwarded attribute without a path",
        "a/src/lib.rs",
        vec![lib(&without), shared()],
    );
    assert_no_failures(&[caught, narrow]);
}

/// Rows where main selects the probe. The unrelated package `b` is not part of the check.
fn assert_probe_kept(mut cases: Vec<Case>) {
    for case in &mut cases {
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

// Round 30: the attribute is read from tokens, so a newline or a comment changes nothing.
#[test]
fn a_newline_or_a_comment_in_a_cfg_attr_path_keeps_the_selection_of_main() {
    let body = "mod x { #[cfg(test)] mod s; }\n";
    let newline = format!("#[\n    cfg_attr(all(), path = \"../../shared\")\n]\n{body}");
    let comment = format!("#[cfg_attr(all(), path /* c */ = \"../../shared\")]\n{body}");
    let out_of_line =
        "#[cfg(test)]\n#[cfg_attr(all(), path /* c */ = \"../../shared/s.rs\")]\nmod s;\n";
    let mut inline_rows = vec![
        case(
            "N1 newline after the opening bracket",
            "shared/s.rs",
            vec![lib(&newline), shared()],
        ),
        case(
            "N2 comment before equals, inline module",
            "shared/s.rs",
            vec![lib(&comment), shared()],
        ),
    ];
    for row in &mut inline_rows {
        row.expect = Expect::Workspace;
    }
    // The parsed path of an out-of-line module is followed, so the row stays narrow.
    let narrow = case(
        "N20 comment before equals, out-of-line module",
        "shared/s.rs",
        vec![lib(out_of_line), shared()],
    );
    inline_rows.push(narrow);
    assert_no_failures(&inline_rows);
}

const PATCH: &str = "[patch.crates-io]\nb = { path = \"b\" }\n";

// N11: a path from [patch] to a package that is not a member.
#[test]
fn a_patched_dependency_that_is_not_a_member_keeps_the_selection_of_main() {
    let uses = "#[cfg(test)]\nuse b::m;\n#[cfg(test)]\nm!(\"../../shared/s.rs\");\n";
    let extern_crate = "#[macro_use]\nextern crate b;\n#[cfg(test)]\nm!(\"../../shared/s.rs\");\n";
    let row = |label: &'static str, source: &str| {
        let mut row = case(
            label,
            "shared/s.rs",
            vec![
                lib(source),
                ("b/src/lib.rs", MACRO_DEFINITION.to_string()),
                shared(),
            ],
        );
        row.a_dependencies = "b = \"0.1.0\"\n";
        row.a_lock = &["b", "r"];
        row.members = "[\"a\", \"k\", \"u\"]";
        row.root_extra = PATCH;
        row
    };
    let mut replaced = row("N11 [replace]", MACRO_CALL);
    replaced.root_extra = "[replace]\n\"b:0.1.0\" = { path = \"b\" }\n";
    assert_probe_kept(vec![
        row("N11 path call", MACRO_CALL),
        row("N11 use", uses),
        row("N11 macro_use", extern_crate),
        replaced,
    ]);
}

// N13, N14, N15: the library of `b` is reached through a link. Only the key forms differ.
#[cfg(unix)]
#[test]
fn a_link_in_a_dependency_target_keeps_the_selection_of_main_for_each_key_form() {
    let row = |label: &'static str, dependency: &'static str, extra: &'static str| {
        let mut row = case(
            label,
            "shared/s.rs",
            vec![
                lib(MACRO_CALL),
                (
                    "b/Cargo.toml",
                    manifest("b", "[lib]\npath = \"../lnk/lib.rs\"\n"),
                ),
                ("real/lib.rs", MACRO_DEFINITION.to_string()),
                shared(),
            ],
        );
        row.links = vec![("lnk", "real")];
        row.a_dependencies = dependency;
        row.a_lock = &["b", "r"];
        row.root_extra = extra;
        row
    };
    assert_probe_kept(vec![
        row("control: plain path key", "b = { path = \"../b\" }\n", ""),
        row(
            "N13 escaped path key",
            "b = { \"p\\u0061th\" = \"../b\" }\n",
            "",
        ),
        row("N14 root patch", "b = \"0.1.0\"\n", PATCH),
        row(
            "N15 escaped workspace key",
            "b = { \"\\u0077orkspace\" = true }\n",
            "[workspace.dependencies]\nb = { path = \"b\" }\n",
        ),
        row(
            "plain workspace key",
            "b = { workspace = true }\n",
            "[workspace.dependencies]\nb = { path = \"b\" }\n",
        ),
    ]);
}

// Round 32, class 1: an unreadable workspace keeps the selection of main. Each row also bumps `q`,
// which only the unrelated member `u` requests.
const CONFIG_INCLUDE: [(&str, &str); 2] = [
    (".cargo/config.toml", "include = [\"x.toml\"]\n"),
    (".cargo/x.toml", ""),
];
const CONFIG_PATHS: [(&str, &str); 3] = [
    (".cargo/config.toml", "paths = [\"vendor\"]\n"),
    (
        "vendor/x/Cargo.toml",
        "[package]\nname = \"x\"\nversion = \"0.1.0\"\n",
    ),
    ("vendor/x/src/lib.rs", ""),
];

fn with_config(mut row: Case, config: &[(&'static str, &str)]) -> Case {
    row.files
        .extend(config.iter().map(|(path, text)| (*path, text.to_string())));
    row
}

#[cfg(unix)]
fn linked_dependency_row(label: &'static str) -> Case {
    let mut row = case(
        label,
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            (
                "b/Cargo.toml",
                manifest("b", "[lib]\npath = \"../lnk/lib.rs\"\n"),
            ),
            ("real/lib.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    row.links = vec![("lnk", "real")];
    row.a_dependencies = "b = { path = \"../b\" }\n";
    row.a_lock = &["b", "r"];
    row
}

fn patched_row(label: &'static str) -> Case {
    let mut row = case(
        label,
        "shared/s.rs",
        vec![
            lib(MACRO_CALL),
            ("b/src/lib.rs", MACRO_DEFINITION.to_string()),
            shared(),
        ],
    );
    row.a_dependencies = "b = \"0.1.0\"\n";
    row.a_lock = &["b", "r"];
    row.members = "[\"a\", \"k\", \"u\"]";
    row.root_extra = PATCH;
    row
}

#[cfg(unix)]
#[test]
fn an_unreadable_workspace_keeps_the_selection_of_main_for_a_linked_dependency() {
    assert_probe_kept(vec![
        linked_dependency_row("C2 control: a readable workspace"),
        with_config(
            linked_dependency_row("U1 config paths without a vendor manifest"),
            &CONFIG_PATHS,
        ),
        with_config(linked_dependency_row("U2 config include"), &CONFIG_INCLUDE),
    ]);
}

#[test]
fn an_unreadable_workspace_keeps_the_selection_of_main_for_a_patched_non_member() {
    assert_probe_kept(vec![
        patched_row("N11 control: a readable workspace"),
        with_config(
            patched_row("U3 config paths without a vendor manifest"),
            &CONFIG_PATHS,
        ),
        with_config(patched_row("U4 config include"), &CONFIG_INCLUDE),
    ]);
}

// Round 32, class 2: `r#` does not change the name of an attribute.
#[test]
fn a_raw_name_in_a_nested_cfg_attr_keeps_the_selection_of_main() {
    let body = "mod x { #[cfg(test)] mod s; }\n";
    let row = |label: &'static str, attribute: &str| {
        case(
            label,
            "shared/s.rs",
            vec![lib(&format!("{attribute}\n{body}")), shared()],
        )
    };
    assert_probe_kept(vec![
        row(
            "plain nested cfg_attr",
            "#[cfg_attr(all(), cfg_attr(all(), path = \"../../shared\"))]",
        ),
        row(
            "raw outer cfg_attr",
            "#[r#cfg_attr(all(), path = \"../../shared\")]",
        ),
        row(
            "raw nested cfg_attr",
            "#[cfg_attr(all(), r#cfg_attr(all(), path = \"../../shared\"))]",
        ),
        row(
            "raw nested cfg_attr and raw path",
            "#[r#cfg_attr(all(), r#cfg_attr(all(), r#path = \"../../shared\"))]",
        ),
    ]);
}

// Round 32, finding 3: a cfg_attr nested deeper than the limit is hidden, not dropped.
#[test]
fn a_deep_cfg_attr_path_on_an_out_of_line_module_keeps_the_selection_of_main() {
    let deep = |levels: usize| {
        let mut inner = "path = \"../../shared/s.rs\"".to_string();
        for _ in 0..levels {
            inner = format!("cfg_attr(all(), {inner})");
        }
        format!("#[cfg(test)]\n#[{inner}]\nmod s;\n")
    };
    let mut narrow = vec![
        case("2 levels", "shared/s.rs", vec![lib(&deep(2)), shared()]),
        case("9 levels", "shared/s.rs", vec![lib(&deep(9)), shared()]),
    ];
    let mut wide = vec![
        case("11 levels", "shared/s.rs", vec![lib(&deep(11)), shared()]),
        case("30 levels", "shared/s.rs", vec![lib(&deep(30)), shared()]),
    ];
    for row in &mut wide {
        row.expect = Expect::Workspace;
    }
    narrow.extend(wide);
    assert_no_failures(&narrow);
}
