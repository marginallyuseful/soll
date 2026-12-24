use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = true\n";

const PACKAGE_JSON: &str =
    "{\n  \"name\": \"trace-skip-fixture\",\n  \"private\": true,\n  \"type\": \"module\"\n}\n";

const CLASSES_TEST: &str = "import test from \"node:test\";\nimport fs from \"node:fs\";\nimport path from \"node:path\";\n\nconst root = path.dirname(import.meta.dirname);\nconst at = (...parts) => path.join(root, parts.join(\"\"));\n\ntest(\"classes\", () => {\n  fs.readFileSync(at(\"rollup\", \".config.mjs\"));\n  fs.readFileSync(at(\"fixt\", \"ures\", \"/input.txt\"));\n  fs.readdirSync(at(\"fixt\", \"ures\"));\n});\n";

const BARREL_TEST: &str = "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport { a } from \"../src/index.mjs\";\n\ntest(\"a\", () => {\n  assert.equal(a, 1);\n});\n";

const LAZY_TEST: &str = "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\n\nasync function neverCalled() {\n  return import(\"../src/lazy.mjs\");\n}\n\ntest(\"lazy\", () => {\n  assert.equal(typeof neverCalled, \"function\");\n});\n";

const B_OK: &str = "export const b = 2;\n";
const B_THROWS: &str = "throw new Error(\"b.mjs top-level failure\");\nexport const b = 2;\n";

fn sources(b: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![
        ("soll.toml", SOLL_TOML),
        ("package.json", PACKAGE_JSON),
        ("package-lock.json", "{\"lockfileVersion\": 3}\n"),
        ("rollup.config.mjs", "export default {};\n"),
        ("fixtures/input.txt", "input\n"),
        ("src/a.mjs", "export const a = 1;\n"),
        ("src/b.mjs", b),
        (
            "src/index.mjs",
            "export { a } from \"./a.mjs\";\nexport { b } from \"./b.mjs\";\n",
        ),
        ("src/lazy.mjs", "export const lazy = 3;\n"),
        ("src/unused.mjs", "export const unused = 4;\n"),
        ("test/a.test.mjs", BARREL_TEST),
        ("test/lazy.test.mjs", LAZY_TEST),
        ("test/classes.test.mjs", CLASSES_TEST),
    ]
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| panic!("git {}: {error}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn committed_repo(files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in files {
        write(root, path, content);
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn soll(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn envelope(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn record(root: &Path, test: &str) -> serde_json::Value {
    let output = soll(
        root,
        &[
            "audit", "--test", test, "--record", "--json", "--", "node", "--test", test,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "audit --record must exit 0 when it ran\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    envelope(&output)
}

fn affected(root: &Path, changed: &str, flags: &[&str]) -> serde_json::Value {
    let output = soll(
        root,
        &[&["affected", "--no-cache", "--changed", changed], flags].concat(),
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    envelope(&output)
}

fn selected_tests(report: &serde_json::Value) -> BTreeMap<String, Vec<String>> {
    report["data"]["tests"]
        .as_array()
        .unwrap_or_else(|| panic!("data.tests missing: {report}"))
        .iter()
        .map(|entry| {
            let reasons = entry["reasons"]
                .as_array()
                .expect("reasons array")
                .iter()
                .map(|reason| reason.as_str().expect("reason string").to_string())
                .collect();
            (entry["path"].as_str().expect("path").to_string(), reasons)
        })
        .collect()
}

fn expect(pairs: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(test, reasons)| {
            (
                test.to_string(),
                reasons.iter().map(|r| r.to_string()).collect(),
            )
        })
        .collect()
}

fn recorded_repo() -> TempDir {
    let repo = committed_repo(&sources(B_OK));
    for test in [
        "test/a.test.mjs",
        "test/lazy.test.mjs",
        "test/classes.test.mjs",
    ] {
        let report = record(repo.path(), test);
        assert_eq!(report["data"]["exitCode"], 0, "{report}");
    }
    repo
}

#[test]
fn affected_without_the_trace_flag_has_no_tests_key() {
    let repo = recorded_repo();
    let report = affected(repo.path(), "src/unused.mjs", &[]);
    assert!(report["data"].get("tests").is_none(), "{report}");
}

#[test]
fn a_change_of_b_selects_the_barrel_test_as_trace_changed() {
    let repo = recorded_repo();
    write(repo.path(), "src/b.mjs", B_THROWS);
    let report = affected(repo.path(), "src/b.mjs", &["--trace"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/a.test.mjs", &["trace-changed"])])
    );
}

#[test]
fn the_trace_rule_alone_selects_the_barrel_test_for_a_change_of_b() {
    let repo = recorded_repo();
    write(repo.path(), "src/b.mjs", B_THROWS);
    let report = affected(repo.path(), "src/b.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/a.test.mjs", &["trace-changed"])])
    );
}

#[test]
fn a_change_of_a_file_that_no_test_read_selects_nothing() {
    let repo = recorded_repo();
    write(repo.path(), "src/unused.mjs", "export const unused = 5;\n");
    let report = affected(repo.path(), "src/unused.mjs", &["--trace"]);
    assert_eq!(selected_tests(&report), expect(&[]));
}

#[test]
fn the_union_keeps_a_static_selection_that_the_trace_did_not_read() {
    let repo = recorded_repo();
    write(repo.path(), "src/lazy.mjs", "export const lazy = 4;\n");
    let report = affected(repo.path(), "src/lazy.mjs", &["--trace"]);
    assert_eq!(
        selected_tests(&report).get("test/lazy.test.mjs"),
        Some(&vec!["static".to_string()])
    );
}

#[test]
fn the_trace_rule_alone_drops_a_static_selection_that_the_trace_did_not_read() {
    let repo = recorded_repo();
    write(repo.path(), "src/lazy.mjs", "export const lazy = 4;\n");
    let report = affected(repo.path(), "src/lazy.mjs", &["--trace-only"]);
    assert_eq!(selected_tests(&report), expect(&[]));
}

#[test]
fn a_test_without_a_trace_is_selected_as_untraced() {
    let repo = committed_repo(&sources(B_OK));
    record(repo.path(), "test/a.test.mjs");
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[
            ("test/classes.test.mjs", &["untraced"]),
            ("test/lazy.test.mjs", &["untraced"]),
        ])
    );
}

#[test]
fn a_failing_run_is_not_recorded_so_the_test_stays_untraced() {
    let repo = committed_repo(&sources(B_THROWS));
    let report = record(repo.path(), "test/a.test.mjs");
    assert_eq!(report["data"]["exitCode"], 1, "{report}");
    let selected = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&selected).get("test/a.test.mjs"),
        Some(&vec!["untraced".to_string()])
    );
}

#[test]
fn a_change_of_a_data_file_selects_the_test_that_read_it() {
    let repo = recorded_repo();
    write(repo.path(), "fixtures/input.txt", "changed\n");
    let report = affected(repo.path(), "src/unused.mjs", &["--trace"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/classes.test.mjs", &["trace-changed"])])
    );
}

#[test]
fn a_change_of_a_config_file_selects_the_test_that_read_it() {
    let repo = recorded_repo();
    write(
        repo.path(),
        "rollup.config.mjs",
        "export default { changed: true };\n",
    );
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/classes.test.mjs", &["trace-changed"])])
    );
}

#[test]
fn a_change_of_the_lockfile_selects_each_traced_test() {
    let repo = recorded_repo();
    write(
        repo.path(),
        "package-lock.json",
        "{\"lockfileVersion\": 3, \"packages\": {}}\n",
    );
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[
            ("test/a.test.mjs", &["trace-changed"]),
            ("test/classes.test.mjs", &["trace-changed"]),
            ("test/lazy.test.mjs", &["trace-changed"]),
        ])
    );
}

#[test]
fn a_new_file_in_a_listed_directory_does_not_select_a_traced_test() {
    let repo = recorded_repo();
    write(repo.path(), "fixtures/extra.txt", "extra\n");
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-m", "add a fixture"]);
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(selected_tests(&report), expect(&[]));
}

#[test]
fn a_new_test_file_is_selected_as_untraced() {
    let repo = recorded_repo();
    write(repo.path(), "test/new.test.mjs", BARREL_TEST);
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-m", "add a test"]);
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/new.test.mjs", &["untraced"])])
    );
}

const SERIAL_RUNNER: &str = "import path from \"node:path\";\nimport { pathToFileURL } from \"node:url\";\n\nfor (const file of process.argv.slice(2)) {\n  await import(pathToFileURL(path.resolve(file)).href);\n}\n";

fn record_batch(root: &Path, tests: &[&str], command: &[&str]) -> Output {
    let mut args = vec!["audit"];
    for test in tests {
        args.extend(["--test", test]);
    }
    args.extend(["--record", "--json", "--"]);
    args.extend_from_slice(command);
    soll(root, &args)
}

fn untraced_tests(root: &Path) -> Vec<String> {
    let report = affected(root, "src/unused.mjs", &["--trace-only"]);
    selected_tests(&report)
        .into_iter()
        .filter(|(_, reasons)| reasons == &["untraced"])
        .map(|(test, _)| test)
        .collect()
}

fn spoofed_node(dir: &Path, version: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("spoofed-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let spoof = bin.join("spoof.cjs");
    std::fs::write(
        &spoof,
        format!(
            "Object.defineProperty(process, 'versions', {{ value: {{ ...process.versions, node: '{version}' }} }});\nObject.defineProperty(process, 'version', {{ value: 'v{version}' }});\n"
        ),
    )
    .unwrap();
    let node = bin.join("node");
    std::fs::write(
        &node,
        format!(
            "#!/bin/sh\nNODE_OPTIONS=\"--require {} $NODE_OPTIONS\" exec node \"$@\"\n",
            spoof.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    node
}

#[test]
fn a_refused_run_removes_the_stored_trace_so_the_test_runs_again() {
    let repo = recorded_repo();
    let node = spoofed_node(repo.path(), "22.22.2");
    let node = node.to_string_lossy();
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/a.test.mjs",
            "--record",
            "--",
            &node,
            "--test",
            "test/a.test.mjs",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(untraced_tests(repo.path()), vec!["test/a.test.mjs"]);
}

#[test]
fn a_run_without_a_record_of_the_test_file_removes_the_stored_trace() {
    let repo = recorded_repo();
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/a.test.mjs",
            "--record",
            "--",
            "node",
            "-e",
            "import('./test/lazy.test.mjs')",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(untraced_tests(repo.path()), vec!["test/a.test.mjs"]);
}

#[test]
fn tests_that_share_one_thread_are_not_recorded() {
    let repo = committed_repo(&sources(B_OK));
    write(repo.path(), "runner.mjs", SERIAL_RUNNER);
    let tests = ["test/a.test.mjs", "test/lazy.test.mjs"];
    let output = record_batch(
        repo.path(),
        &tests,
        &["node", "runner.mjs", tests[0], tests[1]],
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        untraced_tests(repo.path()),
        vec![
            "test/a.test.mjs",
            "test/classes.test.mjs",
            "test/lazy.test.mjs"
        ]
    );
}

#[test]
fn a_batched_run_that_did_not_start_a_test_file_exits_1() {
    let repo = committed_repo(&sources(B_OK));
    let output = record_batch(
        repo.path(),
        &["test/a.test.mjs", "test/lazy.test.mjs"],
        &[
            "node",
            "-e",
            "import('./src/a.mjs').then(() => { require('node:fs').readFileSync('test/lazy.test.mjs'); const url = require('node:url').pathToFileURL(require('node:path').resolve('test/a.test.mjs')).href; new (require('node:worker_threads').Worker)('import(process.argv[2])', { eval: true, argv: [url] }); })",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .contains("no start record of the test file test/lazy.test.mjs"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(untraced_tests(repo.path()).contains(&"test/a.test.mjs".to_string()));
}

#[test]
fn a_failing_batched_run_removes_each_stored_trace() {
    let repo = recorded_repo();
    write(repo.path(), "src/b.mjs", B_THROWS);
    let tests = ["test/a.test.mjs", "test/lazy.test.mjs"];
    let output = record_batch(repo.path(), &tests, &["node", "--test", tests[0], tests[1]]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        untraced_tests(repo.path()),
        vec!["test/a.test.mjs", "test/lazy.test.mjs"]
    );
}

#[test]
fn a_batched_run_stores_the_inputs_of_each_test_file() {
    let repo = committed_repo(&sources(B_OK));
    let tests = [
        "test/a.test.mjs",
        "test/lazy.test.mjs",
        "test/classes.test.mjs",
    ];
    let output = record_batch(
        repo.path(),
        &tests,
        &["node", "--test", tests[0], tests[1], tests[2]],
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(untraced_tests(repo.path()), Vec::<String>::new());
    write(repo.path(), "fixtures/input.txt", "changed\n");
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/classes.test.mjs", &["trace-changed"])])
    );
}

#[test]
fn a_stored_trace_that_does_not_decode_leaves_the_tests_untraced() {
    let repo = recorded_repo();
    let traces = repo.path().join(".git/soll/traces");
    let stored: Vec<_> = std::fs::read_dir(&traces).unwrap().flatten().collect();
    assert_eq!(stored.len(), 3);
    for entry in stored {
        std::fs::write(entry.path(), [0xff, 0xff, 0xff]).unwrap();
    }
    assert_eq!(
        untraced_tests(repo.path()),
        vec![
            "test/a.test.mjs",
            "test/classes.test.mjs",
            "test/lazy.test.mjs"
        ]
    );
}

#[test]
fn a_deleted_input_selects_the_test_that_read_it() {
    let repo = recorded_repo();
    std::fs::remove_file(repo.path().join("src/b.mjs")).unwrap();
    let report = affected(repo.path(), "src/unused.mjs", &["--trace-only"]);
    assert_eq!(
        selected_tests(&report),
        expect(&[("test/a.test.mjs", &["trace-changed"])])
    );
}
