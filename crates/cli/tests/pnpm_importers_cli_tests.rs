use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const ENVIRONMENT: &str = "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {}\n    packageManagerDependencies:\n      pnpm:\n        specifier: 12.4.0\n        version: 12.4.0\n\npackages:\n\n  pnpm@12.4.0:\n    resolution: {integrity: sha512-pnpm==}\n    hasBin: true\n\nsnapshots:\n\n  pnpm@12.4.0: {}\n\n";
const PAD_SOURCE: &str = "import leftPad from 'left-pad';\nexport const pad = leftPad;\n";
const PAD_TEST: &str = "import { pad } from './pad';\nexport const t = pad;\n";
const DIRECT_TEST: &str = "import leftPad from 'left-pad';\nexport const d = leftPad;\n";
const PLAIN_SOURCE: &str = "export const plain = 1;\n";
const PLAIN_TEST: &str = "import { plain } from './plain';\nexport const t = plain;\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, content).unwrap();
}

fn entry(name: &str, specifier: &str, version: &str) -> String {
    format!("      {name}:\n        specifier: {specifier}\n        version: {version}\n")
}

fn importer(dir: &str, dependency: Option<(&str, &str)>) -> String {
    match dependency {
        None => format!("  {dir}: {{}}\n\n"),
        Some((specifier, version)) => format!(
            "  {dir}:\n    dependencies:\n{}\n",
            entry("left-pad", specifier, version)
        ),
    }
}

fn lockfile(importers: &[String], left_pad_version: &str) -> String {
    let importers = importers.concat();
    format!(
        "{ENVIRONMENT}---\nlockfileVersion: '9.0'\n\nimporters:\n\n{importers}packages:\n\n  left-pad@{left_pad_version}:\n    resolution: {{integrity: sha512-leftpad{left_pad_version}==}}\n\nsnapshots:\n\n  left-pad@{left_pad_version}: {{}}\n"
    )
}

fn repo(lock: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write(
        root,
        "package.json",
        "{\"name\":\"demo-root\",\"private\":true}\n",
    );
    write(root, "pnpm-workspace.yaml", "packages:\n  - 'packages/*'\n");
    write(root, "pnpm-lock.yaml", lock);
    for package in ["a", "b"] {
        write(
            root,
            &format!("packages/{package}/package.json"),
            &format!("{{\"name\":\"@demo/{package}\",\"version\":\"1.0.0\"}}\n"),
        );
        write(root, &format!("packages/{package}/src/pad.ts"), PAD_SOURCE);
        write(
            root,
            &format!("packages/{package}/src/pad.test.ts"),
            PAD_TEST,
        );
        write(
            root,
            &format!("packages/{package}/src/direct.test.ts"),
            DIRECT_TEST,
        );
        write(
            root,
            &format!("packages/{package}/src/plain.ts"),
            PLAIN_SOURCE,
        );
        write(
            root,
            &format!("packages/{package}/src/plain.test.ts"),
            PLAIN_TEST,
        );
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn commit_lockfile(root: &Path, content: &str) {
    write(root, "pnpm-lock.yaml", content);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change lockfile"]);
}

fn affected(root: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--base", "baseline"])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn selected_sources(envelope: &serde_json::Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().expect("path is a string").to_string())
        .filter(|path| path.ends_with(".ts"))
        .collect()
}

fn deopts(envelope: &serde_json::Value) -> &Vec<serde_json::Value> {
    envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array")
}

fn expected(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

fn shared_left_pad() -> String {
    importer("packages/b", Some(("^1.3.0", "1.3.0")))
}

#[test]
fn importer_adding_a_resolved_dependency_selects_only_the_importer_files_that_use_it() {
    let base = lockfile(&[importer("packages/a", None), shared_left_pad()], "1.3.0");
    let dir = repo(&base);
    let current = lockfile(
        &[
            importer("packages/a", Some(("^1.3.0", "1.3.0"))),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    commit_lockfile(dir.path(), &current);

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&[
            "packages/a/src/direct.test.ts",
            "packages/a/src/pad.test.ts",
            "packages/a/src/pad.ts",
        ]),
        "{envelope:#}"
    );
    assert!(deopts(&envelope).is_empty(), "{envelope:#}");
    assert_eq!(envelope["data"]["changedPackages"], serde_json::json!([]));
}

#[test]
fn importer_specifier_change_with_the_same_version_stays_inside_the_importer() {
    let both = |specifier: &str| {
        lockfile(
            &[
                importer("packages/a", Some((specifier, "1.3.0"))),
                shared_left_pad(),
            ],
            "1.3.0",
        )
    };
    let dir = repo(&both("^1.0.0"));
    commit_lockfile(dir.path(), &both("~1.3.0"));

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&[
            "packages/a/src/direct.test.ts",
            "packages/a/src/pad.test.ts",
            "packages/a/src/pad.ts",
        ]),
        "{envelope:#}"
    );
    assert!(deopts(&envelope).is_empty(), "{envelope:#}");
}

#[test]
fn importer_change_with_a_new_resolved_version_still_selects_the_package_everywhere() {
    let both = |version: &str| {
        lockfile(
            &[
                importer("packages/a", Some(("^1.3.0", version))),
                importer("packages/b", Some(("^1.3.0", version))),
            ],
            version,
        )
    };
    let dir = repo(&both("1.3.0"));
    commit_lockfile(dir.path(), &both("1.3.1"));

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&[
            "packages/a/src/direct.test.ts",
            "packages/a/src/pad.test.ts",
            "packages/a/src/pad.ts",
            "packages/b/src/direct.test.ts",
            "packages/b/src/pad.test.ts",
            "packages/b/src/pad.ts",
        ]),
        "{envelope:#}"
    );
    assert!(deopts(&envelope).is_empty(), "{envelope:#}");
    assert_eq!(
        envelope["data"]["changedPackages"],
        serde_json::json!(["left-pad"])
    );
}

#[test]
fn importer_without_a_workspace_package_deopts_to_its_directory_and_names_it() {
    let base = lockfile(&[shared_left_pad()], "1.3.0");
    let dir = repo(&base);
    let current = lockfile(
        &[
            importer("packages/ghost", Some(("^1.3.0", "1.3.0"))),
            shared_left_pad(),
        ],
        "1.3.0",
    );
    commit_lockfile(dir.path(), &current);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "package:packages/ghost");
    assert_eq!(records[0]["path"], "pnpm-lock.yaml");
    assert!(
        records[0]["reason"]
            .as_str()
            .unwrap()
            .contains("packages/ghost"),
        "{envelope:#}"
    );
    assert!(selected_sources(&envelope).is_empty(), "{envelope:#}");
}

#[test]
fn environment_change_keeps_the_workspace_deopt_next_to_an_importer_change() {
    let base = lockfile(&[importer("packages/a", None), shared_left_pad()], "1.3.0");
    let dir = repo(&base);
    let current = lockfile(
        &[
            importer("packages/a", Some(("^1.3.0", "1.3.0"))),
            shared_left_pad(),
        ],
        "1.3.0",
    )
    .replace("12.4.0", "12.5.0");
    commit_lockfile(dir.path(), &current);

    let envelope = affected(dir.path());
    let records = deopts(&envelope);

    assert_eq!(records.len(), 1, "{envelope:#}");
    assert_eq!(records[0]["scope"], "workspace");
    assert!(records[0]["reason"]
        .as_str()
        .unwrap()
        .contains("package manager"));
    assert_eq!(selected_sources(&envelope).len(), 10, "{envelope:#}");
}
