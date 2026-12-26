use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const TSCONFIG: &str = r#"{ "compilerOptions": { "outDir": "dist", "rootDir": "src" } }"#;

const SOURCE: &str = "export const value = 1;\n";

const SOURCES: [&str; 20] = [
    "src/alpha.ts",
    "src/beta.tsx",
    "src/gamma.mts",
    "src/deep/delta.ts",
    "src/epsilon.ts",
    "src/zeta.ts",
    "src/eta.ts",
    "src/theta.ts",
    "src/iota.ts",
    "src/kappa.ts",
    "src/mu.ts",
    "src/nu.ts",
    "src/xi.ts",
    "src/omicron.ts",
    "src/pi.ts",
    "src/real.ts",
    "src/missing-twin.ts",
    "src/quux.ts",
    "src/sigma.ts",
    "src/rho.ts",
];

const STATIC_IMPORT_TEST: &str = r#"import { value as alpha } from "../dist/alpha.js";
import { value as beta } from "../dist/beta.js";
import { value as gamma } from "../dist/gamma.js";
import { value as delta } from "../dist/deep/delta.js";

export const values = [alpha, beta, gamma, delta];
"#;

const DYNAMIC_IMPORT_TEST: &str = r#"export async function load() {
  return import("../dist/epsilon.js");
}
"#;

const URL_TEST: &str = r#"export const target = new URL("../dist/zeta.js", import.meta.url);
"#;

const WORKER_URL_TEST: &str = r#"import { Worker } from "node:worker_threads";

export const worker = new Worker(new URL("../dist/eta.js", import.meta.url));
"#;

const WORKER_PATH_TEST: &str = r#"import { Worker } from "node:worker_threads";

export const worker = new Worker("../dist/theta.js");
"#;

const FORK_TEST: &str = r#"import { fork } from "node:child_process";
import { join } from "node:path";

export const child = fork(join(__dirname, "..", "dist", "iota.js"));
"#;

const SPAWN_TEST: &str = r#"import { spawn } from "node:child_process";

export const child = spawn(process.execPath, ["../dist/kappa.js"]);
"#;

const SAME_FOLDER_URL_TEST: &str = r#"export const target = new URL("./lambda.js", import.meta.url);
"#;

const HOST_MODULE: &str = r#"import { fork, spawn } from "node:child_process";
import { Worker } from "node:worker_threads";

export const first = new Worker("./mu.js");
export const second = new Worker(new URL("./nu.js", import.meta.url));
export const third = fork("./xi.js");
export const fourth = spawn("node", ["./omicron.js"]);
export const fifth = new URL("../dist/pi.js", import.meta.url);
"#;

const REAL_FILE_TEST: &str = r#"export const target = new URL("../dist/real.js", import.meta.url);
"#;

const NO_SOURCE_TEST: &str = r#"export const target = new URL("../dist/missing.js", import.meta.url);
"#;

const UNMAPPED_SOURCE_TEST: &str = r#"export const target = new URL("../dist/other.js", import.meta.url);
"#;

const OUTSIDE_OUTPUT_TEST: &str = r#"export const target = new URL("../elsewhere/rho.js", import.meta.url);
"#;

const REMOTE_URL_TEST: &str = r#"export const target = "https://example.invalid/dist/alpha.js";
"#;

const PLAIN_STRING_MODULE: &str = r#"export const NAME = "./quux.js";
"#;

const UNRELATED_CALL_MODULE: &str = r#"function register(path: string): string {
  return path;
}

export const entry = register("./sigma.js");
"#;

const LOCAL_FORK_MODULE: &str = r#"function fork(path: string): string {
  return path;
}

export const entry = fork("./tau.js");
"#;

const STATIC_IMPORT_TEST_PATH: &str = "test/static-import.test.ts";
const DYNAMIC_IMPORT_TEST_PATH: &str = "test/dynamic-import.test.ts";
const URL_TEST_PATH: &str = "test/url.test.ts";
const WORKER_URL_TEST_PATH: &str = "test/worker-url.test.ts";
const WORKER_PATH_TEST_PATH: &str = "test/worker-path.test.ts";
const FORK_TEST_PATH: &str = "test/fork.test.ts";
const SPAWN_TEST_PATH: &str = "test/spawn.test.ts";
const SAME_FOLDER_URL_TEST_PATH: &str = "test/same-folder.test.ts";
const HOST_MODULE_PATH: &str = "src/host.ts";
const REAL_FILE_TEST_PATH: &str = "test/real-file.test.ts";
const NO_SOURCE_TEST_PATH: &str = "test/no-source.test.ts";
const UNMAPPED_SOURCE_TEST_PATH: &str = "test/unmapped-source.test.ts";
const OUTSIDE_OUTPUT_TEST_PATH: &str = "test/outside-output.test.ts";
const REMOTE_URL_TEST_PATH: &str = "test/remote-url.test.ts";
const PLAIN_STRING_MODULE_PATH: &str = "src/plain-string.ts";
const UNRELATED_CALL_MODULE_PATH: &str = "src/unrelated-call.ts";
const LOCAL_FORK_MODULE_PATH: &str = "src/local-fork.ts";

fn fixture_files() -> Vec<(&'static str, &'static str)> {
    let mut files = vec![
        ("package.json", r#"{ "name": "fixture", "private": true }"#),
        ("tsconfig.json", TSCONFIG),
        ("test/lambda.ts", SOURCE),
        ("dist/real.js", "export const value = 1;\n"),
        ("lib/other.ts", SOURCE),
        ("src/tau.ts", SOURCE),
        (STATIC_IMPORT_TEST_PATH, STATIC_IMPORT_TEST),
        (DYNAMIC_IMPORT_TEST_PATH, DYNAMIC_IMPORT_TEST),
        (URL_TEST_PATH, URL_TEST),
        (WORKER_URL_TEST_PATH, WORKER_URL_TEST),
        (WORKER_PATH_TEST_PATH, WORKER_PATH_TEST),
        (FORK_TEST_PATH, FORK_TEST),
        (SPAWN_TEST_PATH, SPAWN_TEST),
        (SAME_FOLDER_URL_TEST_PATH, SAME_FOLDER_URL_TEST),
        (HOST_MODULE_PATH, HOST_MODULE),
        (REAL_FILE_TEST_PATH, REAL_FILE_TEST),
        (NO_SOURCE_TEST_PATH, NO_SOURCE_TEST),
        (UNMAPPED_SOURCE_TEST_PATH, UNMAPPED_SOURCE_TEST),
        (OUTSIDE_OUTPUT_TEST_PATH, OUTSIDE_OUTPUT_TEST),
        (REMOTE_URL_TEST_PATH, REMOTE_URL_TEST),
        (PLAIN_STRING_MODULE_PATH, PLAIN_STRING_MODULE),
        (UNRELATED_CALL_MODULE_PATH, UNRELATED_CALL_MODULE),
        (LOCAL_FORK_MODULE_PATH, LOCAL_FORK_MODULE),
    ];
    files.extend(SOURCES.iter().map(|path| (*path, SOURCE)));
    files
}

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

fn write_all(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
}

fn commit(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write_all(repository.path(), files);
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn repository() -> TempDir {
    commit(&fixture_files())
}

fn selected(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {stdout}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn assert_selects(root: &Path, changed: &str, reader: &str) {
    let files = selected(root, changed);
    assert!(
        files.contains(reader),
        "{changed} does not select {reader}; selected: {files:?}"
    );
}

fn assert_does_not_select(root: &Path, changed: &str, reader: &str) {
    let files = selected(root, changed);
    assert!(
        !files.contains(reader),
        "{changed} selects {reader}; selected: {files:?}"
    );
}

#[test]
fn compiled_output_static_import_through_the_output_folder_selects_the_importer() {
    let repository = repository();
    for source in [
        "src/alpha.ts",
        "src/beta.tsx",
        "src/gamma.mts",
        "src/deep/delta.ts",
    ] {
        assert_selects(repository.path(), source, STATIC_IMPORT_TEST_PATH);
    }
}

#[test]
fn compiled_output_dynamic_import_through_the_output_folder_selects_the_importer() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "src/epsilon.ts",
        DYNAMIC_IMPORT_TEST_PATH,
    );
}

#[test]
fn compiled_output_url_literal_through_the_output_folder_selects_the_test() {
    let repository = repository();
    assert_selects(repository.path(), "src/zeta.ts", URL_TEST_PATH);
}

#[test]
fn compiled_output_worker_url_through_the_output_folder_selects_the_test() {
    let repository = repository();
    assert_selects(repository.path(), "src/eta.ts", WORKER_URL_TEST_PATH);
}

#[test]
fn compiled_output_worker_path_through_the_output_folder_selects_the_test() {
    let repository = repository();
    assert_selects(repository.path(), "src/theta.ts", WORKER_PATH_TEST_PATH);
}

#[test]
fn compiled_output_fork_path_through_the_output_folder_selects_the_test() {
    let repository = repository();
    assert_selects(repository.path(), "src/iota.ts", FORK_TEST_PATH);
}

#[test]
fn compiled_output_spawn_argument_through_the_output_folder_selects_the_test() {
    let repository = repository();
    assert_selects(repository.path(), "src/kappa.ts", SPAWN_TEST_PATH);
}

#[test]
fn compiled_output_url_literal_in_the_same_folder_selects_the_test() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "test/lambda.ts",
        SAME_FOLDER_URL_TEST_PATH,
    );
}

#[test]
fn compiled_output_worker_literal_of_a_module_selects_the_module() {
    let repository = repository();
    assert_selects(repository.path(), "src/mu.ts", HOST_MODULE_PATH);
}

#[test]
fn compiled_output_worker_url_of_a_module_selects_the_module() {
    let repository = repository();
    assert_selects(repository.path(), "src/nu.ts", HOST_MODULE_PATH);
}

#[test]
fn compiled_output_fork_literal_of_a_module_selects_the_module() {
    let repository = repository();
    assert_selects(repository.path(), "src/xi.ts", HOST_MODULE_PATH);
}

#[test]
fn compiled_output_spawn_argument_of_a_module_selects_the_module() {
    let repository = repository();
    assert_selects(repository.path(), "src/omicron.ts", HOST_MODULE_PATH);
}

#[test]
fn compiled_output_url_literal_of_a_module_through_the_output_folder_selects_the_module() {
    let repository = repository();
    assert_selects(repository.path(), "src/pi.ts", HOST_MODULE_PATH);
}

#[test]
fn compiled_output_extended_config_maps_the_output_folder() {
    let repository = commit(&[
        ("package.json", r#"{ "name": "fixture", "private": true }"#),
        (
            "packages/lib/tsconfig.json",
            r#"{ "extends": "./tsconfig.base.json" }"#,
        ),
        (
            "packages/lib/tsconfig.base.json",
            r#"{ "compilerOptions": { "outDir": "lib", "rootDir": "source" } }"#,
        ),
        ("packages/lib/source/engine.ts", SOURCE),
        (
            "packages/lib/test/engine.test.ts",
            r#"export const target = new URL("../lib/engine.js", import.meta.url);"#,
        ),
    ]);
    assert_selects(
        repository.path(),
        "packages/lib/source/engine.ts",
        "packages/lib/test/engine.test.ts",
    );
}

#[test]
fn compiled_output_include_folder_maps_the_output_folder_without_a_root_directory() {
    let repository = commit(&[
        ("package.json", r#"{ "name": "fixture", "private": true }"#),
        (
            "tsconfig.json",
            r#"{ "compilerOptions": { "outDir": "build" }, "include": ["app"] }"#,
        ),
        ("app/engine.ts", SOURCE),
        (
            "test/engine.test.ts",
            r#"export const target = new URL("../build/engine.js", import.meta.url);"#,
        ),
    ]);
    assert_selects(repository.path(), "app/engine.ts", "test/engine.test.ts");
}

#[test]
fn compiled_output_existing_output_file_gives_no_edge_to_the_source() {
    let repository = repository();
    assert_does_not_select(repository.path(), "src/real.ts", REAL_FILE_TEST_PATH);
}

#[test]
fn compiled_output_literal_without_a_source_selects_no_test_for_another_source() {
    let repository = repository();
    assert_does_not_select(
        repository.path(),
        "src/missing-twin.ts",
        NO_SOURCE_TEST_PATH,
    );
}

#[test]
fn compiled_output_source_outside_the_root_directory_selects_no_test() {
    let repository = repository();
    assert_does_not_select(repository.path(), "lib/other.ts", UNMAPPED_SOURCE_TEST_PATH);
}

#[test]
fn compiled_output_literal_outside_the_output_folder_selects_no_test() {
    let repository = repository();
    assert_does_not_select(repository.path(), "src/rho.ts", OUTSIDE_OUTPUT_TEST_PATH);
}

#[test]
fn compiled_output_remote_url_selects_no_test() {
    let repository = repository();
    assert_does_not_select(repository.path(), "src/alpha.ts", REMOTE_URL_TEST_PATH);
}

#[test]
fn compiled_output_plain_string_of_a_module_adds_no_edge() {
    let repository = repository();
    assert_does_not_select(repository.path(), "src/quux.ts", PLAIN_STRING_MODULE_PATH);
}

#[test]
fn compiled_output_unrelated_call_of_a_module_adds_no_edge() {
    let repository = repository();
    assert_does_not_select(
        repository.path(),
        "src/sigma.ts",
        UNRELATED_CALL_MODULE_PATH,
    );
}

#[test]
fn compiled_output_local_fork_function_of_a_module_adds_no_edge() {
    let repository = repository();
    assert_does_not_select(repository.path(), "src/tau.ts", LOCAL_FORK_MODULE_PATH);
}

#[test]
fn compiled_output_unrelated_change_selects_none_of_the_readers() {
    let repository = repository();
    let files = selected(repository.path(), "src/real.ts");
    for reader in [
        STATIC_IMPORT_TEST_PATH,
        DYNAMIC_IMPORT_TEST_PATH,
        URL_TEST_PATH,
        WORKER_URL_TEST_PATH,
        WORKER_PATH_TEST_PATH,
        FORK_TEST_PATH,
        SPAWN_TEST_PATH,
        HOST_MODULE_PATH,
    ] {
        assert!(!files.contains(reader), "selects {reader}: {files:?}");
    }
}

fn module_form_repository(reader: &str) -> TempDir {
    commit(&[
        ("package.json", r#"{ "name": "fixture", "private": true }"#),
        ("tsconfig.json", TSCONFIG),
        ("src/engine.ts", SOURCE),
        ("src/other.ts", SOURCE),
        ("test/engine.test.ts", reader),
    ])
}

#[test]
fn compiled_output_require_through_the_output_folder_selects_the_test() {
    let repository = module_form_repository(
        r#"const { value } = require("../dist/engine.js");
module.exports = { value };
"#,
    );
    assert_selects(repository.path(), "src/engine.ts", "test/engine.test.ts");
    assert_does_not_select(repository.path(), "src/other.ts", "test/engine.test.ts");
}

#[test]
fn compiled_output_export_from_through_the_output_folder_selects_the_test() {
    let repository = module_form_repository(
        r#"export { value } from "../dist/engine.js";
"#,
    );
    assert_selects(repository.path(), "src/engine.ts", "test/engine.test.ts");
    assert_does_not_select(repository.path(), "src/other.ts", "test/engine.test.ts");
}

#[test]
fn compiled_output_import_type_through_the_output_folder_selects_the_test() {
    let repository = module_form_repository(
        r#"import type { Value } from "../dist/engine.js";
export const value: Value | undefined = undefined;
"#,
    );
    assert_selects(repository.path(), "src/engine.ts", "test/engine.test.ts");
    assert_does_not_select(repository.path(), "src/other.ts", "test/engine.test.ts");
}
