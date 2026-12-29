use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const PROBE_BODY: &str = "fn main() {}\n#[test]\nfn probe_test() {}\n";
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

#[derive(Clone, Copy, Debug)]
enum Kind {
    Lib,
    Bin,
    Test,
    Bench,
    Example,
    Build,
}

#[derive(Clone, Copy, Debug)]
enum Way {
    Manifest,
    PathAttribute,
    PathChain,
    Include,
}

#[derive(Clone, Copy, Debug)]
enum Cause {
    LockChange,
    DroppedDependency,
}

const KINDS: [Kind; 6] = [
    Kind::Lib,
    Kind::Bin,
    Kind::Test,
    Kind::Bench,
    Kind::Example,
    Kind::Build,
];
const WAYS: [Way; 4] = [
    Way::Manifest,
    Way::PathAttribute,
    Way::PathChain,
    Way::Include,
];
const CAUSES: [Cause; 2] = [Cause::LockChange, Cause::DroppedDependency];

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

fn lock(registry_version: &str, a_dependencies: &[&str]) -> String {
    let list = |names: &[&str]| {
        if names.is_empty() {
            String::new()
        } else {
            let quoted: Vec<String> = names.iter().map(|n| format!("\"{n}\"")).collect();
            format!("dependencies = [{}]\n", quoted.join(", "))
        }
    };
    format!(
        "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n{}\n[[package]]\nname = \"b\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"k\"\nversion = \"0.1.0\"\n{}\n[[package]]\nname = \"r\"\nversion = \"{registry_version}\"\nsource = \"{REGISTRY}\"\nchecksum = \"r{registry_version}\"\n\n[[package]]\nname = \"x\"\nversion = \"0.1.0\"\n",
        list(a_dependencies),
        list(&["r"]),
    )
}

fn manifest(name: &str, header: &str, dependencies: &str, targets: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{header}\n{dependencies}\n{targets}"
    )
}

const WITH_X: &str = "[dependencies]\nr = \"1\"\nx = { path = \"../x\" }\n";
const WITHOUT_X: &str = "[dependencies]\nr = \"1\"\n";

struct Shape {
    root_file: &'static str,
    depth_prefix: &'static str,
    header: &'static str,
    target: String,
    extra: Vec<(&'static str, String)>,
}

fn shape(kind: Kind, way: Way) -> Shape {
    let (root_file, depth_prefix, key, name) = match kind {
        Kind::Lib => ("a/src/lib.rs", "../../", "lib", ""),
        Kind::Bin => ("a/src/main.rs", "../../", "bin", "tool"),
        Kind::Test => ("a/tests/it.rs", "../../", "test", "it"),
        Kind::Bench => ("a/benches/bn.rs", "../../", "bench", "bn"),
        Kind::Example => ("a/examples/ex.rs", "../../", "example", "ex"),
        Kind::Build => ("a/build.rs", "../", "build", ""),
    };
    let mut extra = Vec::new();
    if !matches!(kind, Kind::Lib) {
        extra.push(("a/src/lib.rs", String::new()));
    }
    let mut header = "";
    let mut target = String::new();
    let body = |declaration: &str| format!("fn main() {{}}\n{declaration}");
    let attribute = |file: &str| {
        format!(
            "#[cfg(test)]\n#[path = \"{depth_prefix}shared/{file}\"]\nmod {};\n",
            file.trim_end_matches(".rs")
        )
    };
    match way {
        Way::Manifest => {
            let manifest_path = "../shared/probe.rs";
            match kind {
                Kind::Build => header = "build = \"../shared/probe.rs\"",
                Kind::Lib => target = format!("[lib]\npath = \"{manifest_path}\"\n"),
                _ => target = format!("[[{key}]]\nname = \"{name}\"\npath = \"{manifest_path}\"\n"),
            }
            extra.push(("shared/probe.rs", PROBE_BODY.to_string()));
            return Shape {
                root_file: "",
                depth_prefix,
                header,
                target,
                extra,
            };
        }
        Way::PathAttribute => {
            extra.push((root_file, body(&attribute("probe.rs"))));
            extra.push(("shared/probe.rs", PROBE_BODY.to_string()));
        }
        Way::PathChain => {
            extra.push((root_file, body(&attribute("mid.rs"))));
            extra.push(("shared/mid.rs", "mod probe;\n".to_string()));
            extra.push(("shared/probe.rs", PROBE_BODY.to_string()));
        }
        Way::Include => {
            extra.push((
                root_file,
                body(&format!(
                    "mod inc {{ include!(\"{depth_prefix}shared/probe.rs\"); }}\n"
                )),
            ));
            extra.push(("shared/probe.rs", PROBE_BODY.to_string()));
        }
    }
    if matches!(kind, Kind::Build) {
        header = "build = \"build.rs\"";
    }
    Shape {
        root_file,
        depth_prefix,
        header,
        target,
        extra,
    }
}

fn build_repository(kind: Kind, way: Way, cause: Cause) -> TempDir {
    let repository = tempfile::tempdir().expect("a temporary directory");
    let root = repository.path();
    git(root, &["init", "-q"]);
    let shape = shape(kind, way);
    let _ = (shape.root_file, shape.depth_prefix);
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"a\", \"b\", \"k\", \"x\"]\nresolver = \"2\"\n",
    );
    write(root, "Cargo.lock", &lock("1.0.0", &["r", "x"]));
    write(
        root,
        "a/Cargo.toml",
        &manifest("a", shape.header, WITH_X, &shape.target),
    );
    for (path, text) in &shape.extra {
        write(root, path, text);
    }
    write(root, "b/Cargo.toml", &manifest("b", "", "", ""));
    write(root, "b/src/lib.rs", "#[test]\nfn b_test() {}\n");
    write(root, "k/Cargo.toml", &manifest("k", "", WITHOUT_X, ""));
    write(root, "k/src/lib.rs", "#[test]\nfn k_test() {}\n");
    write(root, "x/Cargo.toml", &manifest("x", "", "", ""));
    write(root, "x/src/lib.rs", "pub fn f() {}\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "base"]);
    match cause {
        Cause::LockChange => write(root, "Cargo.lock", &lock("1.0.1", &["r", "x"])),
        Cause::DroppedDependency => {
            write(
                root,
                "a/Cargo.toml",
                &manifest("a", shape.header, WITHOUT_X, &shape.target),
            );
            write(root, "Cargo.lock", &lock("1.0.0", &["r"]));
        }
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change"]);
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

fn check_cell(kind: Kind, way: Way, cause: Cause, failures: &mut Vec<String>) {
    let repository = build_repository(kind, way, cause);
    for task in [Some("test"), None] {
        let files = selected(&repository, task);
        let label = format!("{kind:?} {way:?} {cause:?} task={task:?}");
        if !files.contains("shared/probe.rs") {
            failures.push(format!("{label}: shared/probe.rs not selected: {files:?}"));
        }
        if files.contains("b/src/lib.rs") {
            failures.push(format!("{label}: b/src/lib.rs selected: {files:?}"));
        }
    }
}

#[test]
fn files_outside_the_package_folder_are_selected() {
    let mut failures = Vec::new();
    for kind in KINDS {
        for way in WAYS {
            for cause in CAUSES {
                check_cell(kind, way, cause, &mut failures);
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} cells failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn control_file_inside_the_package_folder_is_selected() {
    for cause in CAUSES {
        let repository = tempfile::tempdir().expect("a temporary directory");
        let root = repository.path();
        git(root, &["init", "-q"]);
        write(
            root,
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"k\", \"x\"]\nresolver = \"2\"\n",
        );
        write(root, "Cargo.lock", &lock("1.0.0", &["r", "x"]));
        write(root, "a/Cargo.toml", &manifest("a", "", WITH_X, ""));
        write(root, "a/src/lib.rs", "#[cfg(test)]\nmod inner;\n");
        write(root, "a/src/inner.rs", PROBE_BODY);
        write(root, "b/Cargo.toml", &manifest("b", "", "", ""));
        write(root, "b/src/lib.rs", "#[test]\nfn b_test() {}\n");
        write(root, "k/Cargo.toml", &manifest("k", "", WITHOUT_X, ""));
        write(root, "k/src/lib.rs", "#[test]\nfn k_test() {}\n");
        write(root, "x/Cargo.toml", &manifest("x", "", "", ""));
        write(root, "x/src/lib.rs", "pub fn f() {}\n");
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "base"]);
        match cause {
            Cause::LockChange => write(root, "Cargo.lock", &lock("1.0.1", &["r", "x"])),
            Cause::DroppedDependency => {
                write(root, "a/Cargo.toml", &manifest("a", "", WITHOUT_X, ""));
                write(root, "Cargo.lock", &lock("1.0.0", &["r"]));
            }
        }
        git(root, &["add", "-A"]);
        git(root, &["commit", "-q", "-m", "change"]);
        for task in [Some("test"), None] {
            let files = selected(&repository, task);
            assert!(
                files.contains("a/src/inner.rs"),
                "{cause:?} {task:?}: {files:?}"
            );
            assert!(
                !files.contains("b/src/lib.rs"),
                "{cause:?} {task:?}: {files:?}"
            );
        }
    }
}
