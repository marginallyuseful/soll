use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = true\n";

const PACKAGE_JSON: &str =
    "{\n  \"name\": \"trace-batch-fixture\",\n  \"private\": true,\n  \"type\": \"module\"\n}\n";

const RUNNER: &str = "import { Worker } from \"node:worker_threads\";\nimport { pathToFileURL } from \"node:url\";\nimport path from \"node:path\";\n\nconst [mode, ...files] = process.argv.slice(2);\nconst urls = files.map((file) => pathToFileURL(path.resolve(file)).href);\nif (mode === \"serial\") {\n  for (const url of urls) await import(url);\n} else {\n  await Promise.all(\n    urls.map(\n      (url) =>\n        new Promise((resolve, reject) => {\n          const worker = new Worker(\"import(process.argv[2])\", {\n            eval: true,\n            argv: [url],\n          });\n          worker.on(\"error\", reject);\n          worker.on(\"exit\", resolve);\n        }),\n    ),\n  );\n}\n";

const NODE_TEST_HEADER: &str = "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport fs from \"node:fs\";\n\nconst dir = \"data\";\n";

fn node_test(body: &str) -> String {
    format!("{NODE_TEST_HEADER}{body}")
}

fn plain_test(body: &str) -> String {
    format!("import fs from \"node:fs\";\n\nconst dir = \"data\";\n{body}")
}

fn fixture() -> Vec<(String, String)> {
    let one = node_test(
        "import { one } from \"../src/one.mjs\";\n\ntest(\"one\", () => {\n  assert.equal(one, 11);\n  fs.readFileSync(new URL(`../${dir}/one.txt`, import.meta.url));\n});\n",
    );
    let two = node_test(
        "import { two } from \"../src/two.mjs\";\n\ntest(\"two\", async () => {\n  assert.equal(two, 22);\n  const name = \"dyn\";\n  const loaded = await import(`../src/${name}.mjs`);\n  assert.equal(loaded.dyn, 5);\n  fs.readFileSync(new URL(`../${dir}/two.txt`, import.meta.url));\n});\n",
    );
    let three = node_test(
        "import { three } from \"../src/index.mjs\";\n\ntest(\"three\", () => {\n  assert.equal(three, 33);\n  fs.readFileSync(new URL(`../${dir}/three.txt`, import.meta.url));\n});\n",
    );
    let first = plain_test(
        "import { one } from \"../src/one.mjs\";\n\nfs.readFileSync(new URL(`../${dir}/one.txt`, import.meta.url));\nif (one !== 11) throw new Error(\"one\");\n",
    );
    let second = plain_test(
        "import { two } from \"../src/two.mjs\";\n\nfs.readFileSync(new URL(`../${dir}/two.txt`, import.meta.url));\nif (two !== 22) throw new Error(\"two\");\n",
    );
    [
        ("soll.toml", SOLL_TOML.to_string()),
        ("package.json", PACKAGE_JSON.to_string()),
        ("runner.mjs", RUNNER.to_string()),
        ("data/one.txt", "one\n".to_string()),
        ("data/two.txt", "two\n".to_string()),
        ("data/three.txt", "three\n".to_string()),
        ("src/shared.mjs", "export const shared = 10;\n".to_string()),
        (
            "src/one.mjs",
            "import { shared } from \"./shared.mjs\";\nexport const one = shared + 1;\n"
                .to_string(),
        ),
        ("src/two.mjs", "export const two = 22;\n".to_string()),
        ("src/dyn.mjs", "export const dyn = 5;\n".to_string()),
        ("src/three.mjs", "export const three = 33;\n".to_string()),
        ("src/extra.mjs", "export const extra = 44;\n".to_string()),
        (
            "src/index.mjs",
            "export { three } from \"./three.mjs\";\nexport { extra } from \"./extra.mjs\";\n"
                .to_string(),
        ),
        ("test/one.test.mjs", one),
        ("test/two.test.mjs", two),
        ("test/three.test.mjs", three),
        ("test/first.mjs", first),
        ("test/second.mjs", second),
    ]
    .into_iter()
    .map(|(path, content)| (path.to_string(), content))
    .collect()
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

fn committed_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in fixture() {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn soll(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn envelope(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(0),
        "audit must exit 0 when it ran\nstdout: {stdout}\nstderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn oracle_report(root: &Path, test: &str, command: &[&str]) -> Value {
    let mut args = vec!["audit", "--test", test, "--json", "--"];
    args.extend_from_slice(command);
    args.push(test);
    envelope(&soll(root, &args))["data"].clone()
}

fn batched_reports(root: &Path, tests: &[&str], command: &[&str]) -> Vec<Value> {
    let mut args = vec!["audit"];
    for test in tests {
        args.extend(["--test", test]);
    }
    args.extend(["--json", "--"]);
    args.extend_from_slice(command);
    args.extend_from_slice(tests);
    let data = envelope(&soll(root, &args))["data"].clone();
    data["reports"].as_array().expect("reports array").clone()
}

fn read_set(report: &Value) -> Value {
    serde_json::json!({
        "test": report["test"],
        "tracedPaths": report["tracedPaths"],
        "misses": report["misses"],
        "overSelections": report["overSelections"],
    })
}

fn assert_batch_equals_oracle(tests: &[&str], command: &[&str]) {
    let repo = committed_repo();
    let batched = batched_reports(repo.path(), tests, command);
    assert_eq!(batched.len(), tests.len(), "one report for each test file");
    for (test, report) in tests.iter().zip(&batched) {
        let oracle = oracle_report(repo.path(), test, command);
        assert_eq!(read_set(report), read_set(&oracle), "read set of {test}");
    }
}

fn miss_paths(report: &Value) -> Vec<String> {
    report["misses"]
        .as_array()
        .expect("misses array")
        .iter()
        .map(|miss| miss["path"].as_str().expect("miss path").to_string())
        .collect()
}

const NODE_TESTS: &[&str] = &[
    "test/one.test.mjs",
    "test/two.test.mjs",
    "test/three.test.mjs",
];

#[test]
fn a_batched_audit_of_node_test_files_equals_one_audit_for_each_file() {
    assert_batch_equals_oracle(NODE_TESTS, &["node", "--test"]);
}

#[test]
fn a_batched_audit_attributes_a_different_read_set_to_each_test_file() {
    let repo = committed_repo();
    let reports = batched_reports(repo.path(), NODE_TESTS, &["node", "--test"]);
    assert_eq!(miss_paths(&reports[0]), vec!["data/one.txt"]);
    assert_eq!(miss_paths(&reports[1]), vec!["data/two.txt", "src/dyn.mjs"]);
    assert_eq!(miss_paths(&reports[2]), vec!["data/three.txt"]);
}

#[test]
fn a_batched_audit_of_test_files_in_worker_threads_equals_one_audit_for_each_file() {
    assert_batch_equals_oracle(
        &["test/first.mjs", "test/second.mjs"],
        &["node", "runner.mjs", "threads"],
    );
}

#[test]
fn a_batched_audit_of_test_files_run_in_turn_in_one_thread_equals_one_audit_for_each_file() {
    assert_batch_equals_oracle(
        &["test/first.mjs", "test/second.mjs"],
        &["node", "runner.mjs", "serial"],
    );
}

#[test]
fn a_batched_audit_gives_the_reports_in_the_order_of_the_test_options() {
    let repo = committed_repo();
    let reports = batched_reports(
        repo.path(),
        &["test/two.test.mjs", "test/one.test.mjs"],
        &["node", "--test"],
    );
    let tests: Vec<&str> = reports
        .iter()
        .map(|report| report["test"].as_str().expect("test"))
        .collect();
    assert_eq!(tests, vec!["test/two.test.mjs", "test/one.test.mjs"]);
}
