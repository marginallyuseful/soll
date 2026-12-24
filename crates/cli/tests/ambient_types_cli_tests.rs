use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const GLOBALS_SOURCE: &str = "export const home = process.env.HOME;\n";
const GLOBALS_TEST: &str = "export const t = process.env.HOME;\n";
const PLAIN_SOURCE: &str = "export const plain = 1;\n";
const BARE_IMPORTER: &str = " {}\n";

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

fn dev_dependency(name: &str, version: &str) -> String {
    format!(
        "\n    devDependencies:\n      '{name}':\n        specifier: ^{version}\n        version: {version}\n"
    )
}

fn lockfile(importer_a: &str, importer_b: &str, packages: &[(&str, &str)]) -> String {
    let mut text = format!(
        "lockfileVersion: '9.0'\n\nimporters:\n\n  packages/a:{importer_a}\n  packages/b:{importer_b}\npackages:\n\n"
    );
    for (key, version) in packages {
        text.push_str(&format!(
            "  '{key}':\n    resolution: {{integrity: sha512-{version}==}}\n\n"
        ));
    }
    text.push_str("snapshots:\n\n");
    for (key, _) in packages {
        text.push_str(&format!("  '{key}': {{}}\n\n"));
    }
    text
}

fn repo(lock: &str, tsconfig_a: Option<&str>) -> TempDir {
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
        let src = format!("packages/{package}/src");
        write(root, &format!("{src}/globals.ts"), GLOBALS_SOURCE);
        write(root, &format!("{src}/globals.test.ts"), GLOBALS_TEST);
        write(root, &format!("{src}/plain.ts"), PLAIN_SOURCE);
    }
    if let Some(text) = tsconfig_a {
        write(root, "packages/a/tsconfig.json", text);
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn commit_all(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        write(root, path, content);
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change"]);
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

fn expected(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| path.to_string()).collect()
}

const FILES_OF_A: [&str; 3] = [
    "packages/a/src/globals.test.ts",
    "packages/a/src/globals.ts",
    "packages/a/src/plain.ts",
];
const FILES_OF_B: [&str; 3] = [
    "packages/b/src/globals.test.ts",
    "packages/b/src/globals.ts",
    "packages/b/src/plain.ts",
];

fn types_node_in_b() -> String {
    dev_dependency("@types/node", "20.0.0")
}

fn base_lock() -> String {
    lockfile(
        BARE_IMPORTER,
        &types_node_in_b(),
        &[("@types/node@20.0.0", "20.0.0")],
    )
}

#[test]
fn types_package_added_to_an_importer_selects_every_file_of_that_importer() {
    let dir = repo(&base_lock(), None);
    let current = lockfile(
        &types_node_in_b(),
        &types_node_in_b(),
        &[("@types/node@20.0.0", "20.0.0")],
    );
    commit_all(dir.path(), &[("pnpm-lock.yaml", &current)]);

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&FILES_OF_A),
        "{envelope:#}"
    );
}

#[test]
fn types_package_bump_selects_every_file_of_each_importer_that_lists_it() {
    let both = |version: &str| {
        lockfile(
            &dev_dependency("@types/node", version),
            &dev_dependency("@types/node", version),
            &[(&format!("@types/node@{version}"), version)],
        )
    };
    let dir = repo(&both("20.0.0"), None);
    commit_all(dir.path(), &[("pnpm-lock.yaml", &both("20.1.0"))]);

    let envelope = affected(dir.path());

    let all: Vec<&str> = FILES_OF_A
        .iter()
        .chain(FILES_OF_B.iter())
        .copied()
        .collect();
    assert_eq!(selected_sources(&envelope), expected(&all), "{envelope:#}");
}

#[test]
fn types_package_added_to_package_json_selects_every_file_of_that_package() {
    let dir = repo(&base_lock(), None);
    commit_all(
        dir.path(),
        &[(
            "packages/a/package.json",
            "{\"name\":\"@demo/a\",\"version\":\"1.0.0\",\"devDependencies\":{\"@types/node\":\"^20.0.0\"}}\n",
        )],
    );

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&FILES_OF_A),
        "{envelope:#}"
    );
}

#[test]
fn package_that_tsconfig_lists_in_types_selects_every_file_of_the_importer() {
    let tsconfig = "{\n  // ambient globals\n  \"compilerOptions\": {\n    /* test globals */\n    \"types\": [\"vitest/globals\",],\n  },\n}\n";
    let lock =
        |importer_a: &str| lockfile(importer_a, BARE_IMPORTER, &[("vitest@1.0.0", "vitest100")]);
    let dir = repo(&lock(BARE_IMPORTER), Some(tsconfig));
    commit_all(
        dir.path(),
        &[("pnpm-lock.yaml", &lock(&dev_dependency("vitest", "1.0.0")))],
    );

    let envelope = affected(dir.path());

    assert_eq!(
        selected_sources(&envelope),
        expected(&FILES_OF_A),
        "{envelope:#}"
    );
}

#[test]
fn package_that_tsconfig_does_not_list_selects_no_file_without_an_import() {
    let tsconfig = "{\"compilerOptions\":{\"types\":[\"vitest/globals\"]}}\n";
    let lock = |importer_a: &str| {
        lockfile(
            importer_a,
            BARE_IMPORTER,
            &[("left-pad@1.3.0", "leftpad130")],
        )
    };
    let dir = repo(&lock(BARE_IMPORTER), Some(tsconfig));
    commit_all(
        dir.path(),
        &[(
            "pnpm-lock.yaml",
            &lock(&dev_dependency("left-pad", "1.3.0")),
        )],
    );

    let envelope = affected(dir.path());

    assert!(selected_sources(&envelope).is_empty(), "{envelope:#}");
}

#[test]
fn package_listed_in_types_of_an_extended_tsconfig_selects_every_file_of_the_importer() {
    let tsconfig = "{\"extends\":\"./tsconfig.base\",\"include\":[\"src\"]}\n";
    let base = "{\n  \"compilerOptions\": {\"types\": [\"vitest/globals\"]},\n}\n";
    let lock =
        |importer_a: &str| lockfile(importer_a, BARE_IMPORTER, &[("vitest@1.0.0", "vitest100")]);
    let dir = repo(&lock(BARE_IMPORTER), Some(tsconfig));
    commit_all(
        dir.path(),
        &[
            ("packages/a/tsconfig.base.json", base),
            ("pnpm-lock.yaml", &lock(&dev_dependency("vitest", "1.0.0"))),
        ],
    );

    let envelope = affected(dir.path());

    let selected = selected_sources(&envelope);
    for file in FILES_OF_A {
        assert!(selected.contains(file), "{file}: {envelope:#}");
    }
    assert!(!selected.iter().any(|p| p.starts_with("packages/b/")));
}
