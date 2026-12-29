use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const OTHER_LIB: &str = "other/src/lib.rs";
const TESTED: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";
const USES_F: &str =
    "pub fn u() { x::f() }\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";
const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

type Files = Vec<(String, String)>;

fn file(path: &str, content: &str) -> (String, String) {
    (path.to_string(), content.to_string())
}

fn package(name: &str, version: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n{extra}")
}

fn workspace(extra: &str) -> String {
    format!(
        "[workspace]\nmembers = [\"app\", \"other\"]\nexclude = [\"x\"]\nresolver = \"2\"\n{extra}"
    )
}

fn lock(entries: &[(&str, &str, &[&str], bool)]) -> String {
    let mut out = String::from("version = 4\n");
    for (name, version, dependencies, registry) in entries {
        out.push_str(&format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n"
        ));
        if *registry {
            out.push_str(&format!("source = \"{REGISTRY}\"\nchecksum = \"{name}\"\n"));
        }
        if !dependencies.is_empty() {
            let list: Vec<String> = dependencies.iter().map(|d| format!("\"{d}\"")).collect();
            out.push_str(&format!("dependencies = [{}]\n", list.join(", ")));
        }
    }
    out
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

fn apply(root: &Path, files: &Files) {
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
}

fn selected(from: &Files, to: &Files, task: Option<&str>) -> BTreeSet<String> {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    apply(root, from);
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);
    for (path, _) in from {
        if !to.iter().any(|(other, _)| other == path) {
            std::fs::remove_file(root.join(path)).unwrap();
        }
    }
    apply(root, to);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", "change"]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    command.args(["--base", "HEAD~1", "--no-cache"]);
    let output = command
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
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

fn assert_both_ways(from: &Files, to: &Files) {
    for (a, b, direction) in [(from, to, "forward"), (to, from, "backward")] {
        for task in [Some("test"), None] {
            let found = selected(a, b, task);
            assert!(
                found.contains(OTHER_LIB),
                "{direction}, task {task:?}: {OTHER_LIB} not in {found:?}"
            );
        }
    }
}

fn common(root_extra: &str, app_dependencies: &str) -> Files {
    vec![
        file("Cargo.toml", &workspace(root_extra)),
        file("app/Cargo.toml", &package("app", "0.1.0", app_dependencies)),
        file("app/src/lib.rs", TESTED),
        file(
            "other/Cargo.toml",
            &package(
                "other",
                "0.1.0",
                "[dependencies]\nx = { path = \"../x\" }\n",
            ),
        ),
        file("other/src/lib.rs", USES_F),
        file(
            "x/Cargo.toml",
            &package("x", "0.1.0", "[features]\nf = []\n"),
        ),
        file("x/src/lib.rs", "#[cfg(feature = \"f\")]\npub fn f() {}\n"),
    ]
}

fn crate_with_f(folder: &str, name: &str, version: &str) -> Files {
    vec![
        file(
            &format!("{folder}/Cargo.toml"),
            &package(
                name,
                version,
                "[dependencies]\nx = { path = \"../x\", features = [\"f\"] }\n",
            ),
        ),
        file(&format!("{folder}/src/lib.rs"), TESTED),
    ]
}

fn crate_plain(folder: &str, name: &str, version: &str) -> Files {
    vec![
        file(&format!("{folder}/Cargo.toml"), &package(name, version, "")),
        file(&format!("{folder}/src/lib.rs"), TESTED),
    ]
}

fn state(mut files: Files, extra: Files, locked: String) -> Files {
    files.extend(extra);
    files.push(file("Cargo.lock", &locked));
    files
}

const WITH_F: &[(&str, &str, &[&str], bool)] = &[
    ("app", "0.1.0", &["tool"], false),
    ("other", "0.1.0", &["x"], false),
    ("tool", "0.1.0", &["x"], false),
    ("x", "0.1.0", &[], false),
];

const WITHOUT_F: &[(&str, &str, &[&str], bool)] = &[
    ("app", "0.1.0", &["tool"], false),
    ("other", "0.1.0", &["x"], false),
    ("tool", "0.1.0", &[], false),
    ("x", "0.1.0", &[], false),
];

#[test]
fn a_path_dependency_repointed_to_a_crate_without_the_feature_selects_the_user() {
    let tools = [
        crate_with_f("tool", "tool", "0.1.0"),
        crate_plain("tool2", "tool", "0.1.0"),
    ]
    .concat();
    let from = state(
        common("", "[dependencies]\ntool = { path = \"../tool\" }\n"),
        tools.clone(),
        lock(WITH_F),
    );
    let to = state(
        common("", "[dependencies]\ntool = { path = \"../tool2\" }\n"),
        tools,
        lock(WITHOUT_F),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn a_workspace_dependency_repointed_to_a_crate_without_the_feature_selects_the_user() {
    let tools = [
        crate_with_f("tool", "tool", "0.1.0"),
        crate_plain("tool2", "tool", "0.1.0"),
    ]
    .concat();
    let app = "[dependencies]\ntool = { workspace = true }\n";
    let from = state(
        common(
            "[workspace.dependencies]\ntool = { path = \"tool\" }\n",
            app,
        ),
        tools.clone(),
        lock(WITH_F),
    );
    let to = state(
        common(
            "[workspace.dependencies]\ntool = { path = \"tool2\" }\n",
            app,
        ),
        tools,
        lock(WITHOUT_F),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn another_package_under_the_same_key_selects_the_user() {
    let tools = [
        crate_with_f("tool", "tool", "0.1.0"),
        crate_plain("tool3", "tool3", "0.1.0"),
    ]
    .concat();
    let from = state(
        common(
            "",
            "[dependencies]\nt = { package = \"tool\", path = \"../tool\" }\n",
        ),
        tools.clone(),
        lock(WITH_F),
    );
    let to = state(
        common(
            "",
            "[dependencies]\nt = { package = \"tool3\", path = \"../tool3\" }\n",
        ),
        tools,
        lock(&[
            ("app", "0.1.0", &["tool3"], false),
            ("other", "0.1.0", &["x"], false),
            ("tool3", "0.1.0", &[], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn a_moved_folder_selects_the_user() {
    let tools = [
        crate_with_f("tool", "tool", "0.1.0"),
        crate_plain("vendor/tool", "tool", "0.1.0"),
    ]
    .concat();
    let from = state(
        common("", "[dependencies]\ntool = { path = \"../tool\" }\n"),
        tools.clone(),
        lock(WITH_F),
    );
    let to = state(
        common("", "[dependencies]\ntool = { path = \"../vendor/tool\" }\n"),
        tools,
        lock(WITHOUT_F),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn a_path_fork_replaced_by_a_registry_version_selects_the_user() {
    let fork = crate_with_f("tool", "cfg-if", "1.0.0");
    let from = state(
        common(
            "",
            "[dependencies]\ncfg-if = { path = \"../tool\", version = \"1\" }\n",
        ),
        fork.clone(),
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &["x"], false),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    let to = state(
        common("", "[dependencies]\ncfg-if = \"1\"\n"),
        fork,
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &[], true),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn a_removed_patch_selects_the_user() {
    let fork = crate_with_f("tool", "cfg-if", "1.0.0");
    let app = "[dependencies]\ncfg-if = \"1\"\n";
    let from = state(
        common("[patch.crates-io]\ncfg-if = { path = \"tool\" }\n", app),
        fork.clone(),
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &["x"], false),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    let to = state(
        common("", app),
        fork,
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &[], true),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    assert_both_ways(&from, &to);
}

#[test]
fn a_repointed_patch_selects_the_user() {
    let forks = [
        crate_with_f("tool", "cfg-if", "1.0.0"),
        crate_plain("tool2", "cfg-if", "1.0.0"),
    ]
    .concat();
    let app = "[dependencies]\ncfg-if = \"1\"\n";
    let from = state(
        common("[patch.crates-io]\ncfg-if = { path = \"tool\" }\n", app),
        forks.clone(),
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &["x"], false),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    let to = state(
        common("[patch.crates-io]\ncfg-if = { path = \"tool2\" }\n", app),
        forks,
        lock(&[
            ("app", "0.1.0", &["cfg-if"], false),
            ("cfg-if", "1.0.0", &[], false),
            ("other", "0.1.0", &["x"], false),
            ("x", "0.1.0", &[], false),
        ]),
    );
    assert_both_ways(&from, &to);
}
