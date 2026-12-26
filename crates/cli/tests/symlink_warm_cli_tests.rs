#![cfg(unix)]

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const TSCONFIG: &str =
    "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@app/*\":[\"src/*\"]}}}\n";
const VERSIONED_OFF: &str = "[cache]\nsource-versioned = false\n";
const TEST_FILE: &str = "test/k.test.ts";
const TASKS: [Option<&str>; 2] = [Some("test"), None];
const LINK_TEST: &str =
    "import { a } from '../src/link';\ntest('k', () => { expect(a).toBe(1); });\n";
const ALIAS_TEST: &str = "import { a } from '@app/a';\ntest('k', () => { expect(a).toBe(1); });\n";
const EDITED: &str = "export const edited = true;\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn link(root: &Path, target: &str, path: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    symlink(target, file).expect("a symlink");
}

fn repository(files: &[(&str, &str)], links: &[(&str, &str)], soll_toml: Option<&str>) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    if let Some(soll_toml) = soll_toml {
        write(root, "soll.toml", soll_toml);
    }
    for (path, content) in files {
        write(root, path, content);
    }
    for (path, target) in links {
        link(root, target, path);
    }
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "first"]);
    repository
}

fn envelope(root: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn affected(root: &Path, changed: &str, task: Option<&str>, no_cache: bool) -> BTreeSet<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    if no_cache {
        args.push("--no-cache");
    }
    let value = envelope(root, &args);
    value["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {value}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn edges(root: &Path, file: &str) -> BTreeSet<(String, String)> {
    let value = envelope(root, &["inspect", file]);
    value["data"]["edges"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no edges: {value}"))
        .iter()
        .map(|edge| {
            (
                edge["from"].as_str().unwrap_or_default().to_string(),
                edge["to"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn edit(root: &Path, path: &str, line: &str) {
    let file = root.join(path);
    let mut content = std::fs::read_to_string(&file).expect("a source file");
    content.push_str(line);
    std::fs::write(file, content).expect("an edit");
}

fn warm_equals_cold(root: &Path, changed: &str, task: Option<&str>) -> BTreeSet<String> {
    let warm = affected(root, changed, task, false);
    let fresh = affected(root, changed, task, true);
    assert_eq!(
        warm, fresh,
        "task {task:?}: the warm run differs from --no-cache"
    );
    warm
}

fn selects_in_a_warm_run(
    files: &[(&str, &str)],
    links: &[(&str, &str)],
    changed: &str,
    line: &str,
) {
    for soll_toml in [None, Some(VERSIONED_OFF)] {
        for task in TASKS {
            let repository = repository(files, links, soll_toml);
            let root = repository.path();
            affected(root, changed, task, false);
            edit(root, changed, line);
            let warm = warm_equals_cold(root, changed, task);
            assert!(
                warm.contains(TEST_FILE),
                "task {task:?}, soll.toml {soll_toml:?}: {warm:?}"
            );
        }
    }
}

#[test]
fn a_test_behind_a_symlink_with_a_relative_import_stays_selected_in_a_warm_run() {
    selects_in_a_warm_run(
        &[
            ("lib/real.ts", "export { a } from './dep';\n"),
            ("src/dep.ts", "export const a = 1;\n"),
            (TEST_FILE, LINK_TEST),
        ],
        &[("src/link.ts", "../lib/real.ts")],
        "src/dep.ts",
        EDITED,
    );
}

#[test]
fn a_test_with_an_alias_import_stays_selected_when_tsconfig_is_a_symlink_and_a_source_changes() {
    selects_in_a_warm_run(
        &[
            ("cfg/tsconfig.real.json", TSCONFIG),
            ("src/a.ts", "export const a = 1;\n"),
            (TEST_FILE, ALIAS_TEST),
        ],
        &[("tsconfig.json", "cfg/tsconfig.real.json")],
        "src/a.ts",
        EDITED,
    );
}

#[test]
fn a_test_with_an_alias_import_stays_selected_when_tsconfig_is_a_symlink_and_it_changes() {
    selects_in_a_warm_run(
        &[
            ("cfg/tsconfig.real.json", TSCONFIG),
            ("src/a.ts", "export const a = 1;\n"),
            (TEST_FILE, ALIAS_TEST),
        ],
        &[("tsconfig.json", "cfg/tsconfig.real.json")],
        "cfg/tsconfig.real.json",
        "\n",
    );
}

#[test]
fn a_test_stays_selected_when_the_vitest_config_is_a_symlink_and_it_changes() {
    selects_in_a_warm_run(
        &[
            ("cfg/vitest.real.ts", "export default { test: {} };\n"),
            (TEST_FILE, "test('k', () => 1);\n"),
        ],
        &[("vitest.config.ts", "cfg/vitest.real.ts")],
        "cfg/vitest.real.ts",
        EDITED,
    );
}

#[test]
fn a_new_import_in_the_target_of_a_symlink_reaches_the_importer_in_a_warm_run() {
    for task in TASKS {
        let repository = repository(
            &[
                ("lib/real.ts", "export const a = 1;\n"),
                ("src/dep.ts", "export const d = 1;\n"),
                (TEST_FILE, LINK_TEST),
            ],
            &[("src/link.ts", "../lib/real.ts")],
            None,
        );
        let root = repository.path();
        affected(root, "src/dep.ts", task, false);
        edit(root, "lib/real.ts", "export { d } from '../src/dep';\n");
        let warm = warm_equals_cold(root, "src/dep.ts", task);
        assert!(warm.contains(TEST_FILE), "task {task:?}: {warm:?}");
    }
}

#[test]
fn the_edges_of_main_stay_when_another_reducer_resolves_the_import() {
    let repository = repository(
        &[
            ("tsconfig.json", TSCONFIG),
            ("lib/real.ts", "export { a } from './dep';\n"),
            ("src/dep.ts", "export const a = 1;\n"),
            (
                TEST_FILE,
                "import { a } from '@app/link';\ntest('k', () => a);\n",
            ),
        ],
        &[("src/link.ts", "../lib/real.ts")],
        None,
    );
    let root = repository.path();
    let first = edges(root, TEST_FILE);
    edit(root, "src/dep.ts", EDITED);
    let warm = edges(root, TEST_FILE);
    for (from, to) in [(TEST_FILE, "src/link.ts"), ("src/link.ts", "lib/real.ts")] {
        let edge = (from.to_string(), to.to_string());
        assert!(first.contains(&edge), "missing in the first run: {edge:?}");
        assert!(warm.contains(&edge), "missing in the warm run: {edge:?}");
    }
    assert!(warm_equals_cold(root, "src/dep.ts", Some("test")).contains(TEST_FILE));
}

#[test]
fn a_replaced_import_in_the_target_of_a_symlink_is_followed_in_a_warm_run() {
    for task in TASKS {
        let repository = repository(
            &[
                ("lib/real.ts", "export { a } from './old';\n"),
                ("src/old.ts", "export const a = 1;\n"),
                ("src/new.ts", "export const a = 2;\n"),
                (TEST_FILE, LINK_TEST),
            ],
            &[("src/link.ts", "../lib/real.ts")],
            None,
        );
        let root = repository.path();
        affected(root, "src/new.ts", task, false);
        write(root, "lib/real.ts", "export { a } from './new';\n");
        edit(root, "src/new.ts", EDITED);
        let warm = warm_equals_cold(root, "src/new.ts", task);
        assert!(warm.contains(TEST_FILE), "task {task:?}: {warm:?}");
    }
}
