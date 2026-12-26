use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const READS_VERSION: &str = "pub fn v() -> &'static str {\n    env!(\"CARGO_PKG_VERSION\")\n}\n";
const TEST: &str = "\n#[test]\nfn t() {}\n";

fn package(name: &str, version: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n{extra}")
}

fn lock(entries: &[(&str, &str, &[&str])], registry: &[(&str, &str, &str)]) -> String {
    let mut out = String::from("version = 4\n");
    for (name, version, dependencies) in entries {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        ));
        if !dependencies.is_empty() {
            let quoted: Vec<String> = dependencies.iter().map(|d| format!("\"{d}\"")).collect();
            out.push_str(&format!("dependencies = [{}]\n", quoted.join(", ")));
        }
    }
    for (name, version, checksum) in registry {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{checksum}\"\n"
        ));
    }
    out
}

fn workspace() -> Vec<(String, String)> {
    vec![
        (
            "Cargo.toml".into(),
            "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\nresolver = \"2\"\n".into(),
        ),
        (
            "Cargo.lock".into(),
            lock(
                &[
                    ("a", "0.1.0", &[]),
                    ("b", "0.1.0", &["a"]),
                    ("c", "0.1.0", &[]),
                ],
                &[],
            ),
        ),
        ("a/Cargo.toml".into(), package("a", "0.1.0", "")),
        (
            "a/src/lib.rs".into(),
            format!("pub const M: u8 = 1;\n{TEST}"),
        ),
        (
            "b/Cargo.toml".into(),
            package("b", "0.1.0", "[dependencies]\na = { path = \"../a\" }\n"),
        ),
        ("b/src/lib.rs".into(), format!("pub use a::M;\n{TEST}")),
        ("c/Cargo.toml".into(), package("c", "0.1.0", "")),
        ("c/src/lib.rs".into(), TEST.into()),
    ]
}

fn with(mut files: Vec<(String, String)>, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    for (path, content) in extra {
        files.retain(|(existing, _)| existing != path);
        files.push((path.to_string(), content.to_string()));
    }
    files
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_all(root: &Path, files: &[(String, String)]) {
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
}

fn commit(root: &Path, files: &[(String, String)]) {
    write_all(root, files);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change"]);
}

fn repository(files: &[(String, String)]) -> TempDir {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    commit(root, files);
    repository
}

fn affected(root: &Path, args: &[&str]) -> BTreeSet<String> {
    affected_for_task(root, Some("test"), args)
}

fn affected_for_task(root: &Path, task: Option<&str>, args: &[&str]) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--no-cache"]);
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
        .args(args)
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
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect()
}

fn version_bump_selection(files: Vec<(String, String)>) -> BTreeSet<String> {
    version_bump_selection_for_task(files, Some("test"))
}

fn version_bump_selection_for_task(
    files: Vec<(String, String)>,
    task: Option<&str>,
) -> BTreeSet<String> {
    let a_manifest = files
        .iter()
        .find(|(path, _)| path == "a/Cargo.toml")
        .map(|(_, content)| content.replacen("0.1.0", "0.2.0", 1))
        .expect("a has a manifest");
    let repository = repository(&files);
    let bumped = files
        .iter()
        .find(|(path, _)| path == "Cargo.lock")
        .map(|(_, content)| {
            content.replacen(
                "name = \"a\"\nversion = \"0.1.0\"",
                "name = \"a\"\nversion = \"0.2.0\"",
                1,
            )
        })
        .expect("a lock");
    let change = vec![
        ("Cargo.lock".to_string(), bumped),
        ("a/Cargo.toml".to_string(), a_manifest),
    ];
    commit(repository.path(), &change);
    affected_for_task(repository.path(), task, &["--base", "HEAD~1"])
}

fn assert_kept_in_both_tasks(files: Vec<(String, String)>, expected: &[&str]) {
    let mut failures = Vec::new();
    for task in [Some("test"), None] {
        let selected = version_bump_selection_for_task(files.clone(), task);
        for file in expected {
            if !selected.contains(*file) {
                failures.push(format!(
                    "{file} is missing for task {task:?} in {selected:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn assert_dropped_in_both_tasks(files: Vec<(String, String)>, dropped: &str) {
    let mut failures = Vec::new();
    for task in [Some("test"), None] {
        let selected = version_bump_selection_for_task(files.clone(), task);
        if selected.contains(dropped) {
            failures.push(format!(
                "{dropped} is selected for task {task:?} in {selected:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

fn assert_selects(selected: &BTreeSet<String>, expected: &[&str]) {
    for file in expected {
        assert!(
            selected.contains(*file),
            "{file} is missing in {selected:?}"
        );
    }
}

#[test]
fn a_reader_in_a_target_folder_keeps_the_package_and_its_dependents() {
    let files = with(
        workspace(),
        &[
            ("a/src/lib.rs", &format!("pub mod target;\n{TEST}")),
            ("a/src/target/mod.rs", READS_VERSION),
        ],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_reader_in_a_node_modules_folder_keeps_the_package_and_its_dependents() {
    let files = with(
        workspace(),
        &[
            (
                "a/src/lib.rs",
                &format!("#[path = \"node_modules/v.rs\"]\nmod v;\n{TEST}"),
            ),
            ("a/src/node_modules/v.rs", READS_VERSION),
        ],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_lib_path_outside_the_member_folder_keeps_the_package_and_its_dependents() {
    let files = with(
        workspace(),
        &[
            (
                "a/Cargo.toml",
                &package("a", "0.1.0", "[lib]\npath = \"../shared/a.rs\"\n"),
            ),
            ("a/src/lib.rs", "pub const UNUSED: u8 = 0;\n"),
            (
                "shared/a.rs",
                &format!("{READS_VERSION}pub const M: u8 = 1;\n{TEST}"),
            ),
        ],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_test_path_outside_the_member_folder_keeps_the_package_and_its_dependents() {
    let files = with(
        workspace(),
        &[
            (
                "a/Cargo.toml",
                &package(
                    "a",
                    "0.1.0",
                    "[[test]]\nname = \"o\"\npath = \"../outer/o.rs\"\n",
                ),
            ),
            (
                "outer/o.rs",
                "#[test]\nfn o() {\n    assert_eq!(env!(\"CARGO_PKG_VERSION\"), \"0.1.0\");\n}\n",
            ),
        ],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_reader_in_an_included_file_of_another_extension_keeps_the_package_and_its_dependents() {
    let files = with(
        workspace(),
        &[
            ("a/src/lib.rs", &format!("include!(\"v.in\");\n{TEST}")),
            ("a/src/v.in", READS_VERSION),
        ],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_lock_read_through_a_path_the_scan_cannot_resolve_keeps_the_member() {
    let files = with(
        workspace(),
        &[(
            "c/src/lib.rs",
            "#[test]\nfn t() {\n    for f in [\"../Cargo.lock\"] {\n        assert!(std::fs::read_to_string(f).unwrap().contains(\"0.1.0\"));\n    }\n}\n",
        )],
    );
    assert_selects(&version_bump_selection(files), &["c/src/lib.rs"]);
}

fn lock_reader_in_c(body: &str) -> Vec<(String, String)> {
    with(
        workspace(),
        &[("c/src/lib.rs", &format!("{body}\n#[test]\nfn t() {{}}\n"))],
    )
}

#[test]
fn a_lock_read_through_a_renamed_fs_module_keeps_the_member() {
    let files = lock_reader_in_c(
        "use std::fs as f;\n\n#[test]\nfn r() {\n    for p in [\"../Cargo.lock\"] {\n        assert!(f::read_to_string(p).unwrap().contains(\"0.1.0\"));\n    }\n}",
    );
    assert_selects(&version_bump_selection(files), &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_the_io_reader_and_open_options_keeps_the_member() {
    let files = lock_reader_in_c(
        "use std::fs::OpenOptions;\n\n#[test]\nfn r() -> std::io::Result<()> {\n    for p in [\"../Cargo.lock\"] {\n        let text = std::io::read_to_string(OpenOptions::new().read(true).open(p)?)?;\n        assert!(text.contains(\"0.1.0\"));\n    }\n    Ok(())\n}",
    );
    assert_selects(&version_bump_selection(files), &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_a_renamed_function_keeps_the_member() {
    let files = lock_reader_in_c(
        "use std::fs::read as load;\n\n#[test]\nfn r() {\n    for p in [\"../Cargo.lock\"] {\n        assert!(!load(p).unwrap().is_empty());\n    }\n}",
    );
    assert_selects(&version_bump_selection(files), &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_a_function_pointer_keeps_the_member() {
    let files = lock_reader_in_c(
        "#[test]\nfn r() {\n    let load = std::fs::read_to_string;\n    for p in [\"../Cargo.lock\"] {\n        assert!(load(p).unwrap().contains(\"0.1.0\"));\n    }\n}",
    );
    assert_selects(&version_bump_selection(files), &["c/src/lib.rs"]);
}

#[test]
fn an_import_and_a_read_of_a_literal_path_do_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c(
        "use std::fs::read_to_string;\n\n#[test]\nfn r() {\n    assert!(read_to_string(\"data.txt\").is_err());\n}",
    );
    let selected = version_bump_selection(files);
    assert!(
        !selected.contains("c/src/lib.rs"),
        "c/src/lib.rs is selected in {selected:?}"
    );
}

#[test]
fn a_loop_without_a_file_call_does_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c(
        "#[test]\nfn r() {\n    for p in [\"alpha\"] {\n        assert_eq!(p.len(), 5);\n    }\n}",
    );
    let selected = version_bump_selection(files);
    assert!(
        !selected.contains("c/src/lib.rs"),
        "c/src/lib.rs is selected in {selected:?}"
    );
}

const LOCK_PATH: &str = "[\"../Cargo.lock\"]";

fn function_value_cases() -> Vec<(&'static str, String)> {
    let reader = |head: &str, body: &str| {
        format!("{head}\n\n#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}")
    };
    vec![
        (
            "imported function passed to map",
            reader(
                "use std::fs::read_to_string;",
                "let _ = paths.into_iter().map(read_to_string).count();",
            ),
        ),
        (
            "renamed module function passed to map",
            reader(
                "use std::fs as f;",
                "let _ = paths.into_iter().map(f::read_to_string).count();",
            ),
        ),
        (
            "renamed type function passed to map",
            reader(
                "use std::fs::File as F;",
                "let _ = paths.into_iter().map(F::open).count();",
            ),
        ),
        (
            "renamed function passed to map",
            reader(
                "use std::fs::read_to_string as slurp;",
                "let _ = paths.into_iter().map(slurp).count();",
            ),
        ),
        (
            "imported function bound to a variable",
            reader(
                "use std::fs::read_to_string;",
                "let r = read_to_string;\n    for p in paths {\n        let _ = r(p);\n    }",
            ),
        ),
        (
            "renamed function bound to a variable",
            reader(
                "use std::fs::read_to_string as slurp;",
                "let r = slurp;\n    for p in paths {\n        let _ = r(p);\n    }",
            ),
        ),
        (
            "nested use with a renamed module",
            reader(
                "use std::{io::Read, fs::{self as f}};",
                "let _ = paths.into_iter().map(f::read).count();",
            ),
        ),
    ]
}

#[test]
fn a_lock_read_through_a_function_value_keeps_the_member() {
    let mut missing = Vec::new();
    for (name, body) in function_value_cases() {
        let files = lock_reader_in_c(&body);
        for task in [Some("test"), None] {
            let selected = version_bump_selection_for_task(files.clone(), task);
            if !selected.contains("c/src/lib.rs") {
                missing.push(format!("{name} (task {task:?})"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "c/src/lib.rs is missing for: {missing:#?}"
    );
}

#[test]
fn a_lock_read_through_a_function_that_another_file_re_exports_keeps_the_member() {
    let files = with(
        workspace(),
        &[
            (
                "c/src/lib.rs",
                &format!(
                    "mod r;\n\n#[test]\nfn t() {{\n    for p in {LOCK_PATH} {{\n        let _ = r::slurp(p);\n    }}\n}}\n"
                ),
            ),
            ("c/src/r.rs", "pub use std::fs::read_to_string as slurp;\n"),
        ],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_re_export_of_a_read_function_keeps_the_dependent_member() {
    let mut files = with(
        workspace(),
        &[
            ("Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"d\"]\nresolver = \"2\"\n"),
            (
                "Cargo.lock",
                &lock(
                    &[
                        ("a", "0.1.0", &[]),
                        ("b", "0.1.0", &["a"]),
                        ("c", "0.1.0", &[]),
                        ("d", "0.1.0", &["c"]),
                    ],
                    &[],
                ),
            ),
            ("c/src/lib.rs", &format!("pub use std::fs::read_to_string as slurp;\n{TEST}")),
            (
                "d/Cargo.toml",
                &package("d", "0.1.0", "[dependencies]\nc = { path = \"../c\" }\n"),
            ),
            (
                "d/src/lib.rs",
                &format!(
                    "#[test]\nfn t() {{\n    for p in {LOCK_PATH} {{\n        let _ = c::slurp(p);\n    }}\n}}\n"
                ),
            ),
        ],
    );
    files.sort();
    assert_kept_in_both_tasks(files, &["c/src/lib.rs", "d/src/lib.rs"]);
}

#[test]
fn a_trait_call_that_reads_a_lock_keeps_the_member() {
    let files = lock_reader_in_c(
        "use std::io::Read;\n\n#[test]\nfn r() {\n    for p in [\"../Cargo.lock\"] {\n        let mut file = std::fs::File::open(p).unwrap();\n        let mut text = String::new();\n        Read::read_to_string(&mut file, &mut text).unwrap();\n    }\n}",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_re_export_that_is_not_a_read_name_does_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c("pub use std::collections::BTreeMap as Map;");
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_re_export_of_a_std_name_that_cannot_read_a_file_does_not_keep_an_unrelated_member() {
    for line in [
        "pub use std::io::SeekFrom;",
        "pub use std::io::ErrorKind;",
        "pub use std::io::Error;",
        "pub use std::io::Result;",
        "pub use std::io::SeekFrom as Whence;",
        "pub use std::io::{Error, ErrorKind, Result, SeekFrom};",
        "pub(crate) use std::io::SeekFrom;",
    ] {
        assert_dropped_in_both_tasks(lock_reader_in_c(line), "c/src/lib.rs");
    }
}

#[test]
fn a_re_export_of_a_std_name_that_can_read_a_file_keeps_the_member() {
    for line in [
        "pub use std::fs::File;",
        "pub use std::fs::OpenOptions;",
        "pub use std::io::Read;",
        "pub use std::io::BufRead;",
        "pub use std::io::BufReader;",
        "pub use std::fs::File as F;",
        "pub use std::io::Read as R;",
        "pub use std::io::{SeekFrom, BufReader};",
    ] {
        assert_kept_in_both_tasks(lock_reader_in_c(line), &["c/src/lib.rs"]);
    }
}

#[test]
fn a_type_that_another_file_re_exports_under_an_alias_keeps_the_member_for_a_value_mention() {
    let files = with(
        workspace(),
        &[
            (
                "c/src/lib.rs",
                &format!(
                    "mod r;\n\n#[test]\nfn t() {{\n    let _ = {LOCK_PATH}.into_iter().map(r::F::open).count();\n}}\n"
                ),
            ),
            ("c/src/r.rs", "pub use std::fs::File as F;\n"),
        ],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

fn reader_with_head(head: &str, body: &str) -> Vec<(String, String)> {
    lock_reader_in_c(&format!(
        "{head}\n\n#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}"
    ))
}

#[test]
fn a_lock_read_through_a_qualified_path_in_angle_brackets_keeps_the_member() {
    let files = reader_with_head(
        "",
        "let _ = paths.into_iter().map(<std::fs::File>::open).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_an_imported_type_in_angle_brackets_keeps_the_member() {
    let files = reader_with_head(
        "use std::fs::File;",
        "let _ = paths.into_iter().map(<File>::open).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_a_type_alias_of_a_file_type_keeps_the_member() {
    for (head, body) in [
        (
            "type F = std::fs::File;",
            "let _ = paths.into_iter().map(F::open).count();",
        ),
        (
            "use std::fs::File;\ntype G = File;",
            "let _ = paths.into_iter().map(G::open).count();",
        ),
        (
            "use std::fs::File;\ntype G = File;\ntype H = G;",
            "let _ = paths.into_iter().map(H::open).count();",
        ),
        (
            "type Op = fn(&str) -> std::io::Result<std::fs::File>;",
            "let _ = paths.len();",
        ),
    ] {
        assert_kept_in_both_tasks(reader_with_head(head, body), &["c/src/lib.rs"]);
    }
}

#[test]
fn a_lock_read_through_an_impl_for_a_file_type_keeps_the_member() {
    let files = lock_reader_in_c(&format!(
        "trait R {{\n    fn all(paths: Vec<&str>) -> usize;\n}}\n\nimpl R for std::fs::File {{\n    fn all(paths: Vec<&str>) -> usize {{\n        paths.into_iter().map(Self::open).count()\n    }}\n}}\n\n#[test]\nfn r() {{\n    let _ = {LOCK_PATH};\n}}"
    ));
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_public_type_alias_of_a_file_type_keeps_the_dependent_member() {
    let files = with(
        workspace(),
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"e\"]\nresolver = \"2\"\n",
            ),
            (
                "Cargo.lock",
                &lock(
                    &[
                        ("a", "0.1.0", &[]),
                        ("b", "0.1.0", &["a"]),
                        ("c", "0.1.0", &["e"]),
                        ("e", "0.1.0", &[]),
                    ],
                    &[],
                ),
            ),
            (
                "c/Cargo.toml",
                &package("c", "0.1.0", "[dependencies]\ne = { path = \"../e\" }\n"),
            ),
            (
                "c/src/lib.rs",
                &format!(
                    "use e::F;\n\n#[test]\nfn r() {{\n    let _ = {LOCK_PATH}.into_iter().map(F::open).count();\n}}\n"
                ),
            ),
            ("e/Cargo.toml", &package("e", "0.1.0", "")),
            ("e/src/lib.rs", &format!("pub type F = std::fs::File;\n{TEST}")),
        ],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_file_type_in_the_type_of_a_parameter_a_field_or_a_return_value_does_not_keep_an_unrelated_member(
) {
    for source in [
        "fn go(f: std::fs::File) -> usize {\n    let _ = f;\n    0\n}",
        "use std::fs::File;\nfn go(f: &mut File, n: usize) -> usize {\n    let _ = f;\n    n\n}",
        "use std::fs::File;\nstruct W {\n    file: Option<File>,\n}",
        "use std::fs::File;\nfn make() -> std::io::Result<File> {\n    unimplemented!()\n}",
        "use std::fs::OpenOptions as O;\nfn go(o: &O) -> bool {\n    let _ = o;\n    true\n}",
        "fn go() {\n    assert!(std::fs::File::open(\"data.txt\").is_err());\n}",
    ] {
        let files = lock_reader_in_c(&format!("{source}\n\n#[test]\nfn t() {{}}"));
        assert_dropped_in_both_tasks(files, "c/src/lib.rs");
    }
}

#[test]
fn a_member_that_main_keeps_for_its_version_read_stays_kept_with_a_seek_re_export() {
    let files = with(
        workspace(),
        &[(
            "a/src/lib.rs",
            &format!("pub use std::io::SeekFrom;\n{READS_VERSION}{TEST}"),
        )],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn calls_with_a_literal_path_under_every_import_form_do_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c(
        "use std::fs::{self as f, read_to_string as slurp, File as F};\nuse std::io::{self, Read};\n\n#[test]\nfn r() -> io::Result<()> {\n    assert!(slurp(\"data.txt\").is_err());\n    assert!(f::read(\"data.txt\").is_err());\n    assert!(F::open(\"data.txt\").is_err());\n    let mut text = String::new();\n    let _ = io::stdin().read_to_string(&mut text);\n    Ok(())\n}",
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_local_function_with_a_read_name_and_a_type_mention_do_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c(
        "use std::fs::File;\nuse std::io;\n\nfn load(file: &File) -> io::Result<()> {\n    let _ = file;\n    Ok(())\n}\n\n#[test]\nfn r() {\n    assert_eq!(1, 1);\n}",
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_macro_that_imports_from_its_own_crate_does_not_keep_an_unrelated_member() {
    let files = lock_reader_in_c(
        "macro_rules! bring {\n    () => {\n        use $crate::utils::error::*;\n    };\n}\n\n#[test]\nfn r() {\n    assert_eq!(1, 1);\n}",
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

fn two_registry_dependencies(x: &str, y: &str) -> String {
    lock(
        &[
            ("a", "0.1.0", &["y"]),
            ("b", "0.1.0", &["a"]),
            ("c", "0.1.0", &["x"]),
        ],
        &[("x", x, x), ("y", y, y)],
    )
}

fn registry_workspace() -> Vec<(String, String)> {
    with(
        workspace(),
        &[
            (
                "a/Cargo.toml",
                &package("a", "0.1.0", "[dependencies]\ny = \"1\"\n"),
            ),
            (
                "c/Cargo.toml",
                &package("c", "0.1.0", "[dependencies]\nx = \"1\"\n"),
            ),
            ("Cargo.lock", &two_registry_dependencies("1.0.0", "1.0.0")),
        ],
    )
}

fn lock_change(text: String) -> Vec<(String, String)> {
    vec![("Cargo.lock".to_string(), text)]
}

#[test]
fn a_changed_lock_without_a_base_after_two_lock_commits_keeps_every_changed_dependency() {
    let repository = repository(&registry_workspace());
    let root = repository.path();
    commit(
        root,
        &lock_change(two_registry_dependencies("1.0.1", "1.0.0")),
    );
    commit(
        root,
        &lock_change(two_registry_dependencies("1.0.1", "1.0.1")),
    );
    let selected = affected(root, &["--changed", "Cargo.lock"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_changed_lock_without_a_base_after_a_commit_and_an_edit_keeps_every_changed_dependency() {
    let repository = repository(&registry_workspace());
    let root = repository.path();
    commit(
        root,
        &lock_change(two_registry_dependencies("1.0.1", "1.0.0")),
    );
    write_all(
        root,
        &lock_change(two_registry_dependencies("1.0.1", "1.0.1")),
    );
    let selected = affected(root, &["--changed", "Cargo.lock"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

const LOCK_V1: &str = "[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\ndependencies = [\"a 0.1.0\"]\n\n[[package]]\nname = \"c\"\nversion = \"0.1.0\"\ndependencies = [\"x 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)\"]\n\n[[package]]\nname = \"x\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n\n[metadata]\n\"checksum x 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)\" = \"aaa\"\n";

#[test]
fn a_checksum_change_in_the_metadata_table_of_a_version_1_lock_selects_every_test_file() {
    let files = with(
        workspace(),
        &[
            (
                "c/Cargo.toml",
                &package("c", "0.1.0", "[dependencies]\nx = \"1\"\n"),
            ),
            ("Cargo.lock", LOCK_V1),
        ],
    );
    let repository = repository(&files);
    let root = repository.path();
    commit(root, &lock_change(LOCK_V1.replace("\"aaa\"", "\"bbb\"")));
    let selected = affected(root, &["--base", "HEAD~1"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_committed_deletion_of_the_lock_selects_every_test_file() {
    let repository = repository(&workspace());
    let root = repository.path();
    git(root, &["rm", "-q", "Cargo.lock"]);
    git(root, &["commit", "-q", "-m", "delete the lock"]);
    let selected = affected(root, &["--base", "HEAD~1"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_deletion_of_the_lock_in_the_work_tree_selects_every_test_file() {
    let repository = repository(&workspace());
    let root = repository.path();
    std::fs::remove_file(root.join("Cargo.lock")).unwrap();
    let selected = affected(root, &["--changed", "Cargo.lock", "--base", "HEAD"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_deletion_of_the_lock_without_a_base_selects_every_test_file() {
    let repository = repository(&workspace());
    let root = repository.path();
    std::fs::remove_file(root.join("Cargo.lock")).unwrap();
    let selected = affected(root, &["--changed", "Cargo.lock"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

#[test]
fn a_committed_deletion_of_the_lock_of_a_registry_workspace_selects_every_test_file() {
    let repository = repository(&registry_workspace());
    let root = repository.path();
    git(root, &["rm", "-q", "Cargo.lock"]);
    git(root, &["commit", "-q", "-m", "delete the lock"]);
    let selected = affected(root, &["--base", "HEAD~1"]);
    assert_selects(&selected, &["a/src/lib.rs", "b/src/lib.rs", "c/src/lib.rs"]);
}

fn registry_reader_workspace(c: &str, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut changes = vec![
        (
            "c/Cargo.toml",
            package("c", "0.1.0", "[dependencies]\nregistry_dep = \"1\"\n"),
        ),
        (
            "Cargo.lock",
            lock(
                &[
                    ("a", "0.1.0", &[]),
                    ("b", "0.1.0", &["a"]),
                    ("c", "0.1.0", &["registry_dep"]),
                ],
                &[("registry_dep", "1.0.0", "1")],
            ),
        ),
        ("c/src/lib.rs", format!("{c}{TEST}")),
    ];
    let owned: Vec<(&str, String)> = extra
        .iter()
        .map(|(path, text)| (*path, text.to_string()))
        .collect();
    changes.extend(owned);
    let borrowed: Vec<(&str, &str)> = changes
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    with(workspace(), &borrowed)
}

fn registry_reader(head: &str, body: &str) -> Vec<(String, String)> {
    registry_reader_workspace(
        &format!("{head}\n\n#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}"),
        &[],
    )
}

#[test]
fn a_lock_read_through_an_imported_function_of_a_registry_crate_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::slurp;",
        "let _ = paths.into_iter().map(slurp).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_an_imported_trait_of_a_registry_crate_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::Slurp;",
        "let _ = paths.into_iter().map(|p| p.slurp()).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_a_qualified_function_of_a_registry_crate_keeps_the_member() {
    let files = registry_reader(
        "",
        "let _ = paths.into_iter().map(registry_dep::slurp).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_lock_read_through_a_call_of_a_registry_function_with_a_variable_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::slurp as load;",
        "for p in paths {\n        let _ = load(p);\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_in_a_member_that_main_keeps_for_its_version_read_stays_kept() {
    let files = with(
        registry_workspace(),
        &[(
            "a/src/lib.rs",
            &format!("use y::slurp;\n{READS_VERSION}\npub fn f() -> String {{\n    slurp(\"data.txt\")\n}}\n{TEST}"),
        )],
    );
    assert_selects(
        &version_bump_selection(files),
        &["a/src/lib.rs", "b/src/lib.rs"],
    );
}

#[test]
fn a_call_of_a_registry_function_with_a_literal_path_does_not_keep_an_unrelated_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    assert!(slurp(\"data.txt\").is_empty());\n    assert!(registry_dep::slurp(\"data.txt\").is_empty());\n}\n",
        &[],
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_member_without_a_registry_import_does_not_keep_an_unrelated_member() {
    let files = registry_reader_workspace("#[test]\nfn r() {\n    assert_eq!(1, 1);\n}\n", &[]);
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_registry_function_with_a_path_built_by_concat_keeps_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    let path = concat!(\"../\", \"Car\", \"go.lock\");\n    let _ = slurp(path);\n}\n",
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_with_a_path_built_by_format_keeps_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    let path = format!(\"../{}{}.lock\", \"Car\", \"go\");\n    let _ = slurp(&path);\n}\n",
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_with_a_path_from_a_build_script_keeps_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    let _ = slurp(env!(\"LOCK_PATH\"));\n}\n",
        &[(
            "c/build.rs",
            "fn main() {\n    println!(concat!(\"cargo:rustc-env=LOCK_PATH=\", \"../Car\", \"go.lock\"));\n}\n",
        )],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_with_a_path_from_the_registry_crate_keeps_the_member() {
    let files = registry_reader_workspace(
        "#[test]\nfn r() {\n    let _ = registry_dep::read_lock();\n}\n",
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_with_a_path_from_the_registry_crate_in_a_variable_keeps_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::{lock_path, slurp};\n\n#[test]\nfn r() {\n    let path = lock_path();\n    let _ = slurp(path);\n}\n",
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_with_a_path_from_another_member_keeps_the_member() {
    let files = with(
        registry_reader_workspace(
            "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    let _ = slurp(e::lock_path());\n}\n",
            &[
                (
                    "Cargo.toml",
                    "[workspace]\nmembers = [\"a\", \"b\", \"c\", \"e\"]\nresolver = \"2\"\n",
                ),
                ("e/Cargo.toml", &package("e", "0.1.0", "")),
                (
                    "e/src/lib.rs",
                    "pub fn lock_path() -> String {\n    [\"../\", \"Car\", \"go.lock\"].concat()\n}\n",
                ),
            ],
        ),
        &[
            (
                "c/Cargo.toml",
                &package(
                    "c",
                    "0.1.0",
                    "[dependencies]\nregistry_dep = \"1\"\ne = { path = \"../e\" }\n",
                ),
            ),
            (
                "Cargo.lock",
                &lock(
                    &[
                        ("a", "0.1.0", &[]),
                        ("b", "0.1.0", &["a"]),
                        ("c", "0.1.0", &["e", "registry_dep"]),
                        ("e", "0.1.0", &[]),
                    ],
                    &[("registry_dep", "1.0.0", "1")],
                ),
            ),
        ],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_registry_function_in_a_member_that_names_no_manifest_or_lock_path_does_not_keep_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\n#[test]\nfn r() {\n    let names = [\"data.txt\"];\n    let _ = names.iter().map(slurp).count();\n}\n",
        &[],
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

fn assert_registry_reader_kept(head: &str, body: &str) {
    assert_kept_in_both_tasks(registry_reader(head, body), &["c/src/lib.rs"]);
}

fn assert_std_reader_kept(head: &str, body: &str) {
    let source =
        format!("{head}\n\n#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}{TEST}");
    let files = with(workspace(), &[("c/src/lib.rs", &source)]);
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

fn renamed_registry_reader(
    dependency: &str,
    package_name: &str,
    body: &str,
) -> Vec<(String, String)> {
    let source = format!("#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}{TEST}");
    with(
        registry_reader_workspace(&source, &[]),
        &[
            (
                "c/Cargo.toml",
                &package("c", "0.1.0", &format!("[dependencies]\n{dependency}\n")),
            ),
            (
                "Cargo.lock",
                &lock(
                    &[
                        ("a", "0.1.0", &[]),
                        ("b", "0.1.0", &["a"]),
                        ("c", "0.1.0", &[package_name]),
                    ],
                    &[(package_name, "1.0.0", "1")],
                ),
            ),
        ],
    )
}

#[test]
fn a_call_through_a_leading_path_separator_keeps_the_member() {
    assert_registry_reader_kept(
        "",
        "for p in paths {\n        let _ = ::registry_dep::slurp(p);\n    }",
    );
}

#[test]
fn a_function_value_through_a_leading_path_separator_keeps_the_member() {
    assert_registry_reader_kept(
        "",
        "let _ = paths.into_iter().map(::registry_dep::slurp).count();",
    );
}

#[test]
fn a_qualified_call_after_a_mutable_borrow_keeps_the_member() {
    assert_registry_reader_kept(
        "",
        "for p in paths {\n        let _x = &mut registry_dep::slurp(p);\n    }",
    );
}

#[test]
fn an_imported_call_after_a_mutable_borrow_keeps_the_member() {
    assert_registry_reader_kept(
        "use registry_dep::slurp;\nfn take(_: &mut String) {}",
        "for p in paths {\n        take(&mut slurp(p));\n    }",
    );
}

#[test]
fn an_imported_call_after_a_range_operator_keeps_the_member() {
    assert_registry_reader_kept(
        "use registry_dep::slurp;",
        "for p in paths {\n        for _ in 0..slurp(p) {}\n    }",
    );
}

#[test]
fn a_qualified_call_after_a_range_operator_keeps_the_member() {
    assert_registry_reader_kept(
        "",
        "for p in paths {\n        for _ in 0..registry_dep::count(p) {}\n    }",
    );
}

#[test]
fn a_qualified_call_after_a_struct_update_operator_keeps_the_member() {
    assert_registry_reader_kept(
        "struct W {\n    a: u8,\n}",
        "for p in paths {\n        let _ = W { ..registry_dep::load(p) };\n    }",
    );
}

#[test]
fn a_call_through_super_keeps_the_member() {
    let source = format!(
        "use registry_dep::slurp;\n#[cfg(test)]\nmod tests {{\n    #[test]\n    fn r() {{\n        let paths = {LOCK_PATH};\n        for p in paths {{\n            super::slurp(p);\n        }}\n    }}\n}}{TEST}"
    );
    assert_kept_in_both_tasks(registry_reader_workspace(&source, &[]), &["c/src/lib.rs"]);
}

#[test]
fn a_call_through_crate_keeps_the_member() {
    assert_registry_reader_kept(
        "use registry_dep::slurp;",
        "for p in paths {\n        crate::slurp(p);\n    }",
    );
}

#[test]
fn a_call_through_an_own_module_that_re_exports_the_function_keeps_the_member() {
    assert_registry_reader_kept(
        "mod io {\n    pub use registry_dep::slurp;\n}",
        "for p in paths {\n        io::slurp(p);\n    }",
    );
}

#[test]
fn a_function_value_through_self_and_an_own_re_export_keeps_the_member() {
    assert_registry_reader_kept(
        "mod io {\n    pub use registry_dep::slurp;\n}",
        "let _ = paths.into_iter().map(self::io::slurp).count();",
    );
}

#[test]
fn a_leading_path_call_with_a_module_of_the_crate_name_keeps_the_member() {
    assert_registry_reader_kept(
        "mod registry_dep {}",
        "for p in paths {\n        ::registry_dep::slurp(p);\n    }",
    );
}

#[test]
fn a_qualified_call_of_a_renamed_dependency_keeps_the_member() {
    let files = renamed_registry_reader(
        "rd = { package = \"registry_dep\", version = \"1\" }",
        "registry_dep",
        "for p in paths {\n        rd::slurp(p);\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_function_value_of_a_renamed_dependency_keeps_the_member() {
    let files = renamed_registry_reader(
        "rd = { package = \"registry_dep\", version = \"1\" }",
        "registry_dep",
        "let _ = paths.into_iter().map(rd::slurp).count();",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_through_the_library_name_of_a_package_keeps_the_member() {
    let files = renamed_registry_reader(
        "rust-crypto = \"1\"",
        "rust-crypto",
        "for p in paths {\n        crypto::slurp(p);\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

fn library_name_reader(head: &str, body: &str, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let source =
        format!("{head}\n\n#[test]\nfn r() {{\n    let paths = {LOCK_PATH};\n    {body}\n}}{TEST}");
    let mut changes = vec![
        (
            "c/Cargo.toml",
            package("c", "0.1.0", "[dependencies]\nrust-crypto = \"1\"\n"),
        ),
        (
            "Cargo.lock",
            lock(
                &[
                    ("a", "0.1.0", &[]),
                    ("b", "0.1.0", &["a"]),
                    ("c", "0.1.0", &["rust-crypto"]),
                ],
                &[("rust-crypto", "1.0.0", "1")],
            ),
        ),
        ("c/src/lib.rs", source),
    ];
    changes.extend(extra.iter().map(|(path, text)| (*path, text.to_string())));
    let borrowed: Vec<(&str, &str)> = changes
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    with(workspace(), &borrowed)
}

const LIBRARY_NAME_LOOP: &str = "for p in paths {\n        crypto::slurp(p);\n    }";
const LEADING_LIBRARY_NAME_LOOP: &str = "for p in paths {\n        ::crypto::slurp(p);\n    }";

#[test]
fn a_leading_separator_call_of_a_library_name_keeps_the_member_when_a_module_has_the_name() {
    let files = library_name_reader("mod crypto {}", LEADING_LIBRARY_NAME_LOOP, &[]);
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_leading_separator_call_of_a_library_name_keeps_the_member_when_another_file_has_the_module() {
    let files = library_name_reader(
        "mod m;",
        LEADING_LIBRARY_NAME_LOOP,
        &[("c/src/m.rs", "mod crypto {}\n")],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_of_a_library_name_keeps_the_member_when_another_file_imports_another_item_of_that_name() {
    let files = library_name_reader(
        "mod m;",
        LIBRARY_NAME_LOOP,
        &[("c/src/m.rs", "use crate::n::crypto;\n")],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_of_a_library_name_keeps_the_member_when_another_file_renames_an_import_to_that_name() {
    let files = library_name_reader(
        "mod m;",
        LIBRARY_NAME_LOOP,
        &[("c/src/m.rs", "use std::fmt::Write as crypto;\n")],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_of_a_library_name_keeps_the_member_when_another_file_imports_the_crate() {
    let files = library_name_reader(
        "mod m;",
        LIBRARY_NAME_LOOP,
        &[("c/src/m.rs", "use crypto;\n")],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_of_a_library_name_keeps_the_member_when_an_inner_module_renames_an_import_to_that_name() {
    let files = library_name_reader(
        "mod m {\n    use std::fmt::Write as crypto;\n}",
        LIBRARY_NAME_LOOP,
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_call_of_a_library_name_does_not_keep_the_member_when_the_same_module_has_the_name() {
    let files = library_name_reader(
        "mod crypto {\n    pub fn slurp(_: &str) {}\n}",
        LIBRARY_NAME_LOOP,
        &[],
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_call_of_a_library_name_does_not_keep_the_member_when_an_import_of_the_file_has_the_name() {
    let files = library_name_reader(
        "use std::fmt::Write as crypto;",
        "for p in paths {\n        let _ = crypto::write_str;\n        let _ = p;\n    }",
        &[],
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_precise_capture_before_a_registry_call_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::slurp;\n\nfn f<'a>(p: &'a str) -> impl Sized + use<'a> {\n    slurp(p)\n}",
        "for p in paths {\n        let _ = f(p);\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_precise_capture_before_a_qualified_registry_call_keeps_the_member() {
    let files = registry_reader(
        "fn f<'a>(p: &'a str) -> impl Sized + use<'a> {\n    registry_dep::slurp(p)\n}",
        "for p in paths {\n        let _ = f(p);\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_precise_capture_before_a_std_read_keeps_the_member() {
    assert_std_reader_kept(
        "use std::fs::read_to_string;\n\nfn f<'a>(p: &'a str) -> impl Sized + use<'a> {\n    read_to_string(p)\n}",
        "for p in paths {\n        let _ = f(p);\n    }",
    );
}

#[test]
fn a_precise_capture_without_a_read_does_not_keep_the_member() {
    let files = registry_reader_workspace(
        "use registry_dep::slurp;\n\nfn f<'a>(p: &'a str) -> impl Sized + use<'a> {\n    p.len()\n}\n\n#[test]\nfn r() {\n    assert!(slurp(\"data.txt\").is_empty());\n}\n",
        &[],
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

fn glob_reader(build: &str, lib: &str) -> Vec<(String, String)> {
    let mut files = registry_reader_workspace(&format!("{lib}\n#[test]\nfn r() {{}}\n"), &[]);
    files = with(
        files,
        &[(
            "c/Cargo.toml",
            &package("c", "0.1.0", "[build-dependencies]\nregistry_dep = \"1\"\n"),
        )],
    );
    with(files, &[("c/build.rs", build)])
}

#[test]
fn a_build_script_that_globs_the_manifests_of_the_parent_keeps_the_member() {
    let files = glob_reader(
        "fn main() {\n    registry_dep::glob(\"../Cargo.*\");\n}\n",
        "",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_build_script_that_globs_the_lock_files_of_the_parent_keeps_the_member() {
    let files = glob_reader(
        "fn main() {\n    registry_dep::glob(\"../*.lock\");\n}\n",
        "",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_build_script_that_globs_every_file_of_the_parent_keeps_the_member() {
    let files = glob_reader("fn main() {\n    registry_dep::glob(\"../*\");\n}\n", "");
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_test_that_globs_the_manifests_of_the_parent_keeps_the_member() {
    let files = registry_reader_workspace(
        "#[test]\nfn r() {\n    registry_dep::glob(\"../Cargo.*\");\n}\n",
        &[],
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_build_script_that_globs_source_files_does_not_keep_the_member() {
    let files = glob_reader(
        "fn main() {\n    registry_dep::glob(\"src/*.rs\");\n    registry_dep::glob(\"*\");\n}\n",
        "",
    );
    assert_dropped_in_both_tasks(files, "c/src/lib.rs");
}

#[test]
fn a_raw_const_reference_to_a_registry_call_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::slurp;",
        "for p in paths {\n        let _ = &raw const slurp(p).field;\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn a_raw_identifier_named_use_before_a_registry_call_keeps_the_member() {
    let files = registry_reader(
        "use registry_dep::slurp;",
        "let r#use = 1;\n    for p in paths {\n        let _ = (r#use, slurp(p));\n    }",
    );
    assert_kept_in_both_tasks(files, &["c/src/lib.rs"]);
}

#[test]
fn an_imported_read_after_a_slice_range_operator_keeps_the_member() {
    assert_std_reader_kept(
        "use std::fs::read_to_string;",
        "for p in paths {\n        let _ = &\"x\"[..read_to_string(p).unwrap().len()];\n    }",
    );
}

#[test]
fn an_imported_read_after_a_range_operator_keeps_the_member() {
    assert_std_reader_kept(
        "use std::fs::read_to_string;",
        "for p in paths {\n        for _ in 0..read_to_string(p).unwrap().len() {}\n    }",
    );
}

#[test]
fn an_aliased_read_after_a_range_operator_keeps_the_member() {
    assert_std_reader_kept(
        "use std::fs::read_to_string as slurp;",
        "for p in paths {\n        for _ in 0..slurp(p).unwrap().len() {}\n    }",
    );
}

fn timed_version_bump(source: &str) -> f64 {
    let files = with(workspace(), &[("c/src/lib.rs", &format!("{source}{TEST}"))]);
    (0..3)
        .map(|_| {
            let start = std::time::Instant::now();
            version_bump_selection(files.clone());
            start.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min)
}

fn assert_linear_growth(source: impl Fn(usize) -> String, small: usize, large: usize) {
    let low = timed_version_bump(&source(small));
    let high = timed_version_bump(&source(large));
    let ratio = high / low;
    assert!(
        ratio < 5.5,
        "{small} items took {low:.2}s and {large} items took {high:.2}s: ratio {ratio:.1}"
    );
}

fn assert_registry_member_growth(source: impl Fn(usize) -> String, small: usize, large: usize) {
    let timed = |count: usize| {
        let files = registry_reader_workspace(&source(count), &[]);
        (0..3)
            .map(|_| {
                let start = std::time::Instant::now();
                version_bump_selection(files.clone());
                start.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min)
    };
    let (low, high) = (timed(small), timed(large));
    assert!(
        high / low < 5.5,
        "{small} items took {low:.2}s and {large} items took {high:.2}s"
    );
}

#[test]
fn a_file_with_many_function_scoped_imports_of_one_name_grows_linearly() {
    assert_registry_member_growth(
        |count| {
            (0..count)
                .map(|i| format!("fn f{i}() {{\n    use std::fmt;\n    fmt::write();\n}}\n"))
                .collect()
        },
        5_000,
        20_000,
    );
}

#[test]
fn a_file_with_many_enum_variants_grows_linearly() {
    assert_linear_growth(
        |count| {
            let variants: String = (0..count).map(|i| format!("V{i},\n")).collect();
            format!("pub enum E {{\n{variants}}}\n")
        },
        20_000,
        80_000,
    );
}

#[test]
fn a_file_with_many_function_lines_that_name_a_file_type_grows_linearly() {
    assert_linear_growth(
        |count| {
            (0..count)
                .map(|i| format!("fn f{i}(_x: std::fs::File) {{}}\n"))
                .collect()
        },
        5_000,
        20_000,
    );
}

#[test]
fn a_file_with_a_large_string_table_grows_linearly() {
    assert_linear_growth(
        |count| {
            let words: String = (0..count).map(|i| format!("\"w{i}\",\n")).collect();
            format!("pub const T: &[&str] = &[\n{words}];\n")
        },
        20_000,
        80_000,
    );
}
