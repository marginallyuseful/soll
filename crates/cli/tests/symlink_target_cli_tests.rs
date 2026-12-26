#![cfg(unix)]

use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = false\n";
const TSCONFIG: &str = "{\"compilerOptions\":{\"module\":\"esnext\",\"moduleResolution\":\"bundler\",\"baseUrl\":\".\",\"paths\":{\"@app/*\":[\"src/*\"]}},\"include\":[\"src\",\"test\"]}\n";
const TEST_FILE: &str = "test/k.test.ts";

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

fn link(root: &Path, target: impl AsRef<Path>, path: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    let _ = std::fs::remove_file(&file);
    symlink(target, file).expect("a symlink");
}

fn repository(specifier: &str) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(root, "soll.toml", SOLL_TOML);
    write(root, "tsconfig.json", TSCONFIG);
    write(root, "src/a.ts", "export const a = 1;\n");
    write(root, "src/b.ts", "export const a = 2;\n");
    link(root, "a.ts", "src/link.ts");
    write(
        root,
        TEST_FILE,
        &format!(
            "import {{ a }} from '{specifier}';\ntest('k', () => {{ expect(a).toBe(1); }});\n"
        ),
    );
    git(root, &["init", "--quiet"]);
    commit(root);
    repository
}

fn commit(root: &Path) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "first"]);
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

fn affected(root: &Path, changed: &str, task: &str, no_cache: bool) -> BTreeSet<String> {
    let mut args = vec!["affected", "--changed", changed, "--task", task];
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

fn cache_files(root: &Path) -> usize {
    walk(&root.join(".git/soll"))
}

fn walk(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| {
                if entry.path().is_dir() {
                    walk(&entry.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

fn warm_equals_cold(root: &Path, changed: &str, task: &str) -> BTreeSet<String> {
    let cold = affected(root, changed, task, false);
    assert!(
        cache_files(root) > 0,
        "the first run wrote no cache, so the second run is not warm"
    );
    let warm = affected(root, changed, task, false);
    let fresh = affected(root, changed, task, true);
    assert_eq!(
        warm, fresh,
        "task {task}: the warm run differs from --no-cache"
    );
    assert_eq!(
        warm, cold,
        "task {task}: the warm run differs from the cold run"
    );
    warm
}

fn edit(root: &Path, path: &str) {
    let file = root.join(path);
    let mut content = std::fs::read_to_string(&file).expect("a source file");
    content.push_str("export const edited = true;\n");
    std::fs::write(file, content).expect("an edit");
}

fn file_symlink_case(task: &str) {
    let repository = repository("../src/link");
    let root = repository.path();
    affected(root, "src/a.ts", task, false);
    assert!(cache_files(root) > 0, "the first run wrote no cache");
    edit(root, "src/a.ts");
    let warm = warm_equals_cold(root, "src/a.ts", task);
    assert!(warm.contains(TEST_FILE), "task {task}: {warm:?}");
}

#[test]
fn a_test_behind_a_file_symlink_stays_selected_in_a_warm_run_for_the_test_task() {
    file_symlink_case("test");
}

#[test]
fn a_test_behind_a_file_symlink_stays_selected_in_a_warm_run_for_the_default_task() {
    file_symlink_case("typecheck");
}

#[test]
fn the_edge_of_main_stays_when_another_reducer_resolves_the_import() {
    let repository = repository("@app/link");
    let root = repository.path();
    let graph = edges(root, TEST_FILE);
    let literal = (TEST_FILE.to_string(), "src/link.ts".to_string());
    let target = ("src/link.ts".to_string(), "src/a.ts".to_string());
    assert!(
        graph.contains(&literal),
        "the literal edge is gone: {graph:?}"
    );
    assert!(
        graph.contains(&target),
        "the target edge is missing: {graph:?}"
    );
    edit(root, "src/a.ts");
    assert!(warm_equals_cold(root, "src/a.ts", "test").contains(TEST_FILE));
}

#[test]
fn a_symlink_that_changes_its_target_between_runs_follows_the_new_target() {
    let repository = repository("../src/link");
    let root = repository.path();
    affected(root, "src/b.ts", "test", false);
    link(root, "b.ts", "src/link.ts");
    edit(root, "src/b.ts");
    let warm = warm_equals_cold(root, "src/b.ts", "test");
    assert!(warm.contains(TEST_FILE), "{warm:?}");
    let old = affected(root, "src/a.ts", "test", false);
    assert_eq!(old, affected(root, "src/a.ts", "test", true));
}

#[test]
fn a_symlink_that_points_outside_the_repository_adds_no_edge() {
    let outside = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write(outside.path(), "outside.ts", "export const a = 3;\n");
    let repository = repository("../src/link");
    let root = repository.path();
    link(root, outside.path().join("outside.ts"), "src/link.ts");
    commit(root);
    let graph = edges(root, TEST_FILE);
    assert!(
        graph.iter().all(|(_, to)| !to.contains("outside")),
        "{graph:?}"
    );
    edit(root, "src/a.ts");
    let warm = warm_equals_cold(root, "src/a.ts", "test");
    assert!(!warm.contains(TEST_FILE), "{warm:?}");
}

#[test]
fn a_symlinked_folder_gives_the_same_selection_in_a_warm_run_and_without_cache() {
    let repository = repository("../src/linkdir/a");
    let root = repository.path();
    write(root, "lib/a.ts", "export const a = 4;\n");
    link(root, "../lib", "src/linkdir");
    commit(root);
    affected(root, "lib/a.ts", "test", false);
    edit(root, "lib/a.ts");
    warm_equals_cold(root, "lib/a.ts", "test");
}

fn folder_repository(specifier: &str) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(root, "soll.toml", SOLL_TOML);
    write(root, "tsconfig.json", TSCONFIG);
    write(root, "src/real/a.ts", "export const a = 1;\n");
    write(root, "src/real/index.ts", "export const i = 1;\n");
    link(root, "real", "src/linkdir");
    write(
        root,
        TEST_FILE,
        &format!(
            "import {{ a }} from '{specifier}';\ntest('k', () => {{ expect(a).toBe(1); }});\n"
        ),
    );
    git(root, &["init", "--quiet"]);
    commit(root);
    repository
}

fn folder_case(specifier: &str, task: &str) {
    let repository = folder_repository(specifier);
    let root = repository.path();
    let cold = affected(root, "src/real/a.ts", task, true);
    assert!(cold.contains(TEST_FILE), "task {task}: {cold:?}");
    affected(root, "src/real/a.ts", task, false);
    edit(root, "src/real/a.ts");
    let warm = warm_equals_cold(root, "src/real/a.ts", task);
    assert!(warm.contains(TEST_FILE), "task {task}: {warm:?}");
}

#[test]
fn a_test_behind_a_symlinked_folder_is_selected_for_the_test_task() {
    folder_case("../src/linkdir/a", "test");
}

#[test]
fn a_test_behind_a_symlinked_folder_is_selected_for_the_default_task() {
    folder_case("../src/linkdir/a", "typecheck");
}

#[test]
fn a_test_behind_a_symlinked_folder_is_selected_with_an_extension() {
    folder_case("../src/linkdir/a.ts", "test");
}

#[test]
fn a_test_behind_a_symlinked_folder_is_selected_for_a_dot_segment_path() {
    folder_case("../src/./linkdir/../linkdir/a", "test");
}

#[test]
fn the_edge_of_main_stays_next_to_the_edge_through_a_symlinked_folder() {
    let repository = folder_repository("../src/linkdir/a");
    let root = repository.path();
    write(
        root,
        TEST_FILE,
        "import { a } from '../src/real/a';\nimport { b } from '../src/linkdir/a';\ntest('k', () => { expect(a + b).toBe(2); });\n",
    );
    commit(root);
    let graph = edges(root, TEST_FILE);
    let literal = (TEST_FILE.to_string(), "src/real/a.ts".to_string());
    assert!(
        graph.contains(&literal),
        "the edge of main is gone: {graph:?}"
    );
    let value = envelope(root, &["inspect", TEST_FILE]);
    let count = value["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| edge["to"] == "src/real/a.ts")
        .count();
    assert_eq!(count, 1, "{value}");
    assert!(affected(root, "src/real/a.ts", "test", true).contains(TEST_FILE));
}

#[test]
fn an_alias_that_another_reducer_resolves_keeps_its_edge() {
    let repository = folder_repository("@app/real/a");
    let root = repository.path();
    let graph = edges(root, TEST_FILE);
    let literal = (TEST_FILE.to_string(), "src/real/a.ts".to_string());
    assert!(
        graph.contains(&literal),
        "the edge of main is gone: {graph:?}"
    );
    assert!(affected(root, "src/real/a.ts", "test", true).contains(TEST_FILE));
}

#[test]
fn a_symlinked_folder_that_points_outside_the_repository_adds_no_edge() {
    let outside = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write(outside.path(), "a.ts", "export const a = 3;\n");
    let repository = folder_repository("../src/linkdir/a");
    let root = repository.path();
    link(root, outside.path(), "src/linkdir");
    commit(root);
    let graph = edges(root, TEST_FILE);
    assert!(
        graph
            .iter()
            .all(|(_, to)| to == "tsconfig.json" || !to.contains("a.ts")),
        "{graph:?}"
    );
    assert!(!affected(root, "src/real/a.ts", "test", true).contains(TEST_FILE));
}

#[test]
fn a_symlinked_folder_that_changes_its_target_follows_the_new_target() {
    let repository = folder_repository("../src/linkdir/a");
    let root = repository.path();
    write(root, "src/other/a.ts", "export const a = 5;\n");
    link(root, "other", "src/linkdir");
    commit(root);
    assert!(affected(root, "src/other/a.ts", "test", true).contains(TEST_FILE));
    assert!(!affected(root, "src/real/a.ts", "test", true).contains(TEST_FILE));
}

fn selection(root: &Path, changed: &str, task: &str) -> BTreeSet<String> {
    let mut args = vec!["affected", "--changed", changed, "--no-cache"];
    if task != "default" {
        args.extend(["--task", task]);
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

fn form_repository(files: &[(&str, &str)], through_link: bool, importer: &str) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(root, "soll.toml", SOLL_TOML);
    write(root, "tsconfig.json", TSCONFIG);
    for (path, content) in files {
        write(root, &format!("src/real/{path}"), content);
    }
    if through_link {
        link(root, "real", "src/linkdir");
    }
    let dir = if through_link { "linkdir" } else { "real" };
    write(root, TEST_FILE, &importer.replace("{l}", dir));
    git(root, &["init", "--quiet"]);
    commit(root);
    repository
}

fn form_case(files: &[(&str, &str)], importer: &str, changed: &str, selects_test: bool) {
    let mut problems = Vec::new();
    for task in ["test", "default"] {
        let control = form_repository(files, false, importer);
        let expected = selection(control.path(), changed, task);
        if selects_test {
            assert!(
                expected.contains(TEST_FILE),
                "task {task}: the real path misses the test: {expected:?}"
            );
        }
        let linked = form_repository(files, true, importer);
        let found = selection(linked.path(), changed, task);
        if found != expected {
            problems.push(format!(
                "task {task}: link {found:?}, real path {expected:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

const A_TS: (&str, &str) = ("a.ts", "export const a = 1;\nexport type T = number;\n");
const USER: &str = "test('k', () => { expect(1).toBe(1); });\n";

fn reexport_case(statement: &str, selects_test: bool) {
    let importer = format!("import '../src/barrel';\n{USER}");
    let barrel = statement.to_string();
    let repository = |through_link: bool| {
        let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
        let root = repository.path();
        write(root, "soll.toml", SOLL_TOML);
        write(root, "tsconfig.json", TSCONFIG);
        write(root, "src/real/a.ts", A_TS.1);
        let dir = if through_link { "linkdir" } else { "real" };
        if through_link {
            link(root, "real", "src/linkdir");
        }
        write(root, "src/barrel.ts", &barrel.replace("{l}", dir));
        write(root, TEST_FILE, &importer);
        git(root, &["init", "--quiet"]);
        commit(root);
        repository
    };
    let mut problems = Vec::new();
    for task in ["test", "default"] {
        let control = repository(false);
        let expected = selection(control.path(), "src/real/a.ts", task);
        if selects_test {
            assert!(expected.contains(TEST_FILE), "task {task}: {expected:?}");
        }
        let linked = repository(true);
        let found = selection(linked.path(), "src/real/a.ts", task);
        if found != expected {
            problems.push(format!(
                "task {task}: link {found:?}, real path {expected:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn a_named_re_export_through_a_symlinked_folder_selects_the_test() {
    reexport_case("export { a } from './{l}/a';\n", true);
}

#[test]
fn a_wildcard_re_export_through_a_symlinked_folder_selects_the_test() {
    reexport_case("export * from './{l}/a';\n", true);
}

#[test]
fn a_namespace_re_export_through_a_symlinked_folder_selects_the_test() {
    reexport_case("export * as n from './{l}/a';\n", true);
}

#[test]
fn a_type_re_export_through_a_symlinked_folder_matches_the_real_path() {
    reexport_case("export type { T } from './{l}/a';\n", false);
}

#[test]
fn a_type_import_before_a_value_import_through_the_link_selects_the_test() {
    form_case(
        &[A_TS],
        &format!("import type {{ T }} from '../src/{{l}}/a';\nimport {{ a }} from '../src/{{l}}/a';\n{USER}"),
        "src/real/a.ts",
        true,
    );
}

#[test]
fn a_type_import_through_the_real_path_keeps_the_value_import_through_the_link() {
    let importer = format!(
        "import type {{ T }} from '../src/real/a';\nimport {{ a }} from '../src/{{l}}/a';\n{USER}"
    );
    form_case(&[A_TS], &importer, "src/real/a.ts", true);
}

#[test]
fn a_value_import_through_the_link_before_a_type_import_through_the_real_path_selects_the_test() {
    let importer = format!(
        "import {{ a }} from '../src/{{l}}/a';\nimport type {{ T }} from '../src/real/a';\n{USER}"
    );
    form_case(&[A_TS], &importer, "src/real/a.ts", true);
}

fn target_case(file: &str, content: &str, import: &str) {
    let importer = format!("{import}\n{USER}");
    form_case(
        &[(file, content)],
        &importer,
        &format!("src/real/{file}"),
        true,
    );
}

#[test]
fn a_js_target_with_an_extension_is_selected() {
    target_case(
        "a.js",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/a.js';",
    );
}

#[test]
fn a_jsx_target_with_an_extension_is_selected() {
    target_case(
        "a.jsx",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/a.jsx';",
    );
}

#[test]
fn a_mjs_target_with_an_extension_is_selected() {
    target_case(
        "a.mjs",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/a.mjs';",
    );
}

#[test]
fn a_json_target_with_an_extension_is_selected() {
    target_case(
        "a.json",
        "{\"a\":1}\n",
        "import a from '../src/{l}/a.json';",
    );
}

#[test]
fn a_css_target_with_an_extension_is_selected() {
    target_case(
        "a.css",
        ".a { color: red; }\n",
        "import '../src/{l}/a.css';",
    );
}

#[test]
fn a_js_target_without_an_extension_is_selected() {
    target_case(
        "a.js",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/a';",
    );
}

#[test]
fn a_jsx_target_without_an_extension_is_selected() {
    target_case(
        "a.jsx",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/a';",
    );
}

#[test]
fn an_index_js_target_without_an_extension_is_selected() {
    target_case(
        "subj/index.js",
        "export const a = 1;\n",
        "import { a } from '../src/{l}/subj/index';",
    );
}

#[test]
fn the_type_edge_of_main_stays_next_to_the_value_edge_through_the_link() {
    let importer = format!(
        "import type {{ T }} from '../src/real/a';\nimport {{ a }} from '../src/linkdir/a';\n{USER}"
    );
    let repository = form_repository(&[A_TS], true, &importer);
    let value = envelope(repository.path(), &["inspect", TEST_FILE]);
    let to_real: Vec<(bool, String)> = value["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .filter(|edge| edge["to"] == "src/real/a.ts" && edge["from"] == TEST_FILE)
        .map(|edge| {
            (
                edge["isTypeOnly"].as_bool().unwrap_or_default(),
                edge["rawSpecifier"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )
        })
        .collect();
    assert!(
        to_real.contains(&(true, "../src/real/a".to_string())),
        "the type edge of main is gone: {to_real:?}"
    );
    assert!(
        to_real.iter().any(|(type_only, _)| !type_only),
        "the value edge is missing: {to_real:?}"
    );
}

#[test]
fn a_re_export_and_a_js_target_through_the_link_give_the_same_selection_warm_and_cold() {
    let repository = form_repository(
        &[A_TS, ("b.js", "export const b = 1;\n")],
        true,
        &format!("import '../src/barrel';\nimport {{ b }} from '../src/linkdir/b.js';\n{USER}"),
    );
    let root = repository.path();
    write(root, "src/barrel.ts", "export * from './linkdir/a';\n");
    commit(root);
    for (changed, task) in [("src/real/a.ts", "test"), ("src/real/b.js", "test")] {
        affected(root, changed, task, false);
        edit(root, changed);
        let warm = warm_equals_cold(root, changed, task);
        assert!(warm.contains(TEST_FILE), "{changed}: {warm:?}");
        commit(root);
    }
}
