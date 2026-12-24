use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = true\n";

const PACKAGE_JSON: &str =
    "{\n  \"name\": \"trace-audit-fixture\",\n  \"private\": true,\n  \"type\": \"module\"\n}\n";

const BARREL_SOURCES: &[(&str, &str)] = &[
    ("soll.toml", SOLL_TOML),
    ("package.json", PACKAGE_JSON),
    ("src/a.mjs", "export const a = 1;\n"),
    (
        "src/b.mjs",
        "throw new Error(\"b.mjs top-level failure\");\nexport const b = 2;\n",
    ),
    (
        "src/index.mjs",
        "export { a } from \"./a.mjs\";\nexport { b } from \"./b.mjs\";\n",
    ),
    (
        "test/a.test.mjs",
        "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport { a } from \"../src/index.mjs\";\n\ntest(\"a\", () => {\n  assert.equal(a, 1);\n});\n",
    ),
    ("src/computed.mjs", "export const computed = 4;\n"),
    (
        "test/dynamic.test.mjs",
        "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\n\nconst name = [\"computed\", \"mjs\"].join(\".\");\n\ntest(\"dynamic\", async () => {\n  const loaded = await import(`../src/${name}`);\n  assert.equal(loaded.computed, 4);\n});\n",
    ),
    ("src/lazy.mjs", "export const lazy = 3;\n"),
    (
        "test/lazy.test.mjs",
        "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\n\nasync function neverCalled() {\n  return import(\"../src/lazy.mjs\");\n}\n\ntest(\"lazy\", () => {\n  assert.equal(typeof neverCalled, \"function\");\n});\n",
    ),
];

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

fn committed_repo(sources: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    for (path, content) in sources {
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

fn envelope(output: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn audit_json(root: &Path, test: &str) -> serde_json::Value {
    let output = soll(
        root,
        &[
            "audit", "--test", test, "--json", "--", "node", "--test", test,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "audit must exit 0 when it ran\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    envelope(&output)
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .expect("array")
        .iter()
        .map(|item| item.as_str().expect("string").to_string())
        .collect()
}

fn miss_paths(report: &serde_json::Value) -> Vec<String> {
    report["data"]["misses"]
        .as_array()
        .expect("misses array")
        .iter()
        .map(|miss| miss["path"].as_str().expect("miss path").to_string())
        .collect()
}

fn miss_classes(report: &serde_json::Value) -> Vec<String> {
    report["data"]["misses"]
        .as_array()
        .expect("misses array")
        .iter()
        .map(|miss| miss["class"].as_str().expect("miss class").to_string())
        .collect()
}

#[test]
fn audit_reports_the_command_exit_code_and_still_exits_zero() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_json(repo.path(), "test/a.test.mjs");
    assert_eq!(report["data"]["exitCode"], 1);
}

fn audit_text(root: &Path, test: &str) -> String {
    let output = soll(
        root,
        &["audit", "--test", test, "--", "node", "--test", test],
    );
    assert_eq!(output.status.code(), Some(0));
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn audit_json_report_says_the_lists_are_incomplete_when_the_command_fails() {
    let repo = committed_repo(BARREL_SOURCES);
    let failed = audit_json(repo.path(), "test/a.test.mjs");
    assert_eq!(failed["data"]["exitCode"], 1);
    assert_eq!(failed["data"]["incomplete"], true);
    let passed = audit_json(repo.path(), "test/lazy.test.mjs");
    assert_eq!(passed["data"]["exitCode"], 0);
    assert_eq!(passed["data"]["incomplete"], false);
}

#[test]
fn audit_text_report_says_the_lists_are_incomplete_when_the_command_fails() {
    let repo = committed_repo(BARREL_SOURCES);
    let failed = audit_text(repo.path(), "test/a.test.mjs");
    assert!(
        failed.contains("incomplete: the command exited with 1, so the lists can miss files\n"),
        "{failed}"
    );
    let passed = audit_text(repo.path(), "test/lazy.test.mjs");
    assert!(!passed.contains("incomplete"), "{passed}");
}

#[test]
fn audit_report_says_the_lists_are_incomplete_when_a_signal_ends_the_command() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--json",
            "--",
            "sh",
            "-c",
            "node --test test/lazy.test.mjs; kill -9 $$",
        ],
    );
    let report = envelope(&output);
    assert_eq!(report["data"]["exitCode"], serde_json::Value::Null);
    assert_eq!(report["data"]["incomplete"], true);
}

#[test]
fn audit_reports_a_closure_file_that_the_run_did_not_read_as_an_over_selection() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_json(repo.path(), "test/lazy.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(miss_paths(&report), Vec::<String>::new());
    assert_eq!(
        strings(&report["data"]["overSelections"]),
        vec!["src/lazy.mjs"]
    );
}

#[test]
fn audit_output_is_identical_between_runs() {
    let repo = committed_repo(BARREL_SOURCES);
    let first = audit_json(repo.path(), "test/a.test.mjs");
    let second = audit_json(repo.path(), "test/a.test.mjs");
    assert_eq!(first["data"], second["data"]);
}

#[test]
fn audit_exits_non_zero_when_the_command_cannot_start() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/a.test.mjs",
            "--",
            "soll-audit-command-that-does-not-exist",
        ],
    );
    assert_ne!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("soll-audit-command-that-does-not-exist"),
        "{stderr}"
    );
}

const FILTER_TEST: &str = "import test from \"node:test\";\nimport fs from \"node:fs\";\n\ntest(\"filter\", () => {\n  fs.readFileSync(new URL(\"../node_modules/dep/package.json\", import.meta.url));\n  fs.readFileSync(new URL(\"../node_modules/dep/index.js\", import.meta.url));\n  fs.readFileSync(new URL(\"../../outside.txt\", import.meta.url));\n});\n";

fn repo_with_dependency_and_outside_file() -> (TempDir, std::path::PathBuf) {
    let parent = TempDir::new().expect("create temp dir");
    let root = parent.path().join("repo");
    std::fs::create_dir_all(root.join("test")).unwrap();
    std::fs::write(root.join("soll.toml"), SOLL_TOML).unwrap();
    std::fs::write(root.join("package.json"), PACKAGE_JSON).unwrap();
    std::fs::write(root.join(".gitignore"), "node_modules\n").unwrap();
    std::fs::write(root.join("test/filter.test.mjs"), FILTER_TEST).unwrap();
    std::fs::write(parent.path().join("outside.txt"), "outside\n").unwrap();
    git(&root, &["init", "--initial-branch=main"]);
    git(&root, &["config", "user.email", "test@test.com"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "init"]);
    std::fs::create_dir_all(root.join("node_modules/dep")).unwrap();
    std::fs::write(root.join("node_modules/dep/package.json"), "{}\n").unwrap();
    std::fs::write(
        root.join("node_modules/dep/index.js"),
        "module.exports = 1;\n",
    )
    .unwrap();
    (parent, root)
}

#[test]
fn audit_keeps_only_the_manifest_of_a_dependency_and_drops_files_outside_the_repository() {
    let (_parent, root) = repo_with_dependency_and_outside_file();
    let report = audit_json(&root, "test/filter.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(miss_paths(&report), vec!["node_modules/dep/package.json"]);
    assert_eq!(miss_classes(&report), vec!["config"]);
}

#[test]
fn audit_exits_non_zero_and_names_node_when_node_is_missing() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["audit", "--test", "test/a.test.mjs", "--", "node"])
        .current_dir(repo.path())
        .env("PATH", repo.path().join("no-such-bin"))
        .output()
        .expect("spawn soll binary");
    assert_ne!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("failed to spawn node"), "{stderr}");
}

#[test]
fn audit_exits_non_zero_when_the_test_file_is_not_in_the_graph() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/missing.test.mjs",
            "--",
            "node",
            "--version",
        ],
    );
    assert_ne!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("test file not in graph"), "{stderr}");
}

#[test]
fn audit_prints_the_failure_as_a_json_envelope_with_json() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/missing.test.mjs",
            "--json",
            "--",
            "node",
            "--version",
        ],
    );
    assert_ne!(output.status.code(), Some(0));
    let report = envelope(&output);
    assert_eq!(report["ok"], false);
    assert_eq!(report["data"], serde_json::Value::Null);
}

const CLASS_SOURCES: &[(&str, &str)] = &[
    ("soll.toml", SOLL_TOML),
    ("package.json", PACKAGE_JSON),
    ("package-lock.json", "{\"lockfileVersion\": 3}\n"),
    ("rollup.config.mjs", "export default {};\n"),
    ("fixtures/input.txt", "input\n"),
    ("src/helper.mjs", "export const helper = 1;\n"),
    (
        "test/classes.test.mjs",
        "import test from \"node:test\";\nimport fs from \"node:fs\";\nimport path from \"node:path\";\n\nconst root = path.dirname(import.meta.dirname);\nconst at = (...parts) => path.join(root, parts.join(\"\"));\n\ntest(\"classes\", () => {\n  fs.readFileSync(at(\"rollup\", \".config.mjs\"));\n  fs.readFileSync(at(\"package-lock\", \".json\"));\n  fs.readFileSync(at(\"package\", \".json\"));\n  fs.readFileSync(at(\"fixt\", \"ures\", \"/input.txt\"));\n  fs.readFileSync(at(\"src\", \"/helper.mjs\"));\n  fs.readdirSync(at(\"fixt\", \"ures\"));\n});\n",
    ),
];

#[test]
fn audit_classifies_each_miss_as_module_config_discovery_or_data() {
    let repo = committed_repo(CLASS_SOURCES);
    let report = audit_json(repo.path(), "test/classes.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    let classes: Vec<(String, String)> = miss_paths(&report)
        .into_iter()
        .zip(miss_classes(&report))
        .collect();
    let expected: Vec<(String, String)> = [
        ("fixtures", "discovery"),
        ("fixtures/input.txt", "data"),
        ("package-lock.json", "config"),
        ("package.json", "config"),
        ("rollup.config.mjs", "config"),
        ("src/helper.mjs", "module"),
    ]
    .iter()
    .map(|(path, class)| (path.to_string(), class.to_string()))
    .collect();
    assert_eq!(classes, expected);
}

#[test]
fn audit_text_report_names_the_class_of_each_miss() {
    let repo = committed_repo(CLASS_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/classes.test.mjs",
            "--",
            "node",
            "--test",
            "test/classes.test.mjs",
        ],
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("  discovery fixtures\n"), "{text}");
    assert!(text.contains("  config rollup.config.mjs\n"), "{text}");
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

fn audit_with_spoofed_node(version: &str) -> Output {
    let repo = committed_repo(BARREL_SOURCES);
    let node = spoofed_node(repo.path(), version);
    let node = node.to_string_lossy();
    soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--",
            &node,
            "--test",
            "test/lazy.test.mjs",
        ],
    )
}

#[test]
fn audit_refuses_a_node_that_cannot_record_module_loads() {
    let versions = [
        "20.19.5", "21.7.3", "22.14.9", "22.15.0", "22.22.0", "22.22.2", "23.4.0", "23.5.0",
        "23.11.1", "23.99.99", "24.0.0", "24.11.0", "25.0.0", "25.0.9",
    ];
    for version in versions {
        let output = audit_with_spoofed_node(version);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_ne!(output.status.code(), Some(0), "{version}: {stderr}");
        assert!(
            stderr.contains("soll audit needs node"),
            "{version}: {stderr}"
        );
        assert!(
            stderr.contains(&format!("found v{version}")),
            "{version}: {stderr}"
        );
    }
}

#[test]
fn audit_accepts_a_node_that_can_record_module_loads() {
    let versions = [
        "22.22.3",
        "22.22.4",
        "22.23.0",
        "22.24.0",
        "24.11.1",
        "24.11.2",
        "24.12.0",
        "24.13.0",
        "24.24.0",
        "25.1.0",
        "25.9.0",
        "26.0.0",
        "26.8.0-alpha.0",
        "26.15.1",
    ];
    for version in versions {
        let output = audit_with_spoofed_node(version);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{version}: {stderr}");
        assert!(
            !stderr.contains("soll audit needs node"),
            "{version}: {stderr}"
        );
    }
}

#[test]
fn audit_names_the_patch_borders_in_the_refusal() {
    let output = audit_with_spoofed_node("22.22.2");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected = "soll audit needs node >= 22.22.3 on 22, >= 24.11.1 on 24, >= 25.1.0 on 25, or >= 26.0.0; found v22.22.2";
    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn audit_refuses_a_refused_node_that_starts_after_a_supported_node() {
    let repo = committed_repo(BARREL_SOURCES);
    let node = spoofed_node(repo.path(), "24.11.0");
    let script = format!(
        "node --test test/lazy.test.mjs; {} -e 0",
        node.to_string_lossy()
    );
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--",
            "sh",
            "-c",
            &script,
        ],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("found v24.11.0"), "{stderr}");
}

#[test]
fn audit_exits_non_zero_when_the_trace_has_no_module_load() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &["audit", "--test", "test/lazy.test.mjs", "--", "/bin/true"],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("soll: no module loads were traced"),
        "{stderr}"
    );
}

#[test]
fn audit_does_not_warn_when_the_trace_has_a_module_load() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--",
            "node",
            "--test",
            "test/lazy.test.mjs",
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("no module loads were traced"), "{stderr}");
}

#[test]
fn audit_reports_the_module_that_a_computed_dynamic_import_loads_as_a_static_miss() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_json(repo.path(), "test/dynamic.test.mjs");
    assert_eq!(report["ok"], true);
    assert_eq!(report["data"]["test"], "test/dynamic.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(miss_paths(&report), vec!["src/computed.mjs"]);
    assert_eq!(miss_classes(&report), vec!["module"]);
    assert_eq!(strings(&report["data"]["overSelections"]).len(), 0);
}

#[test]
fn audit_prints_a_sorted_text_report_without_json() {
    let repo = committed_repo(BARREL_SOURCES);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/dynamic.test.mjs",
            "--",
            "node",
            "--test",
            "test/dynamic.test.mjs",
        ],
    );
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("test: test/dynamic.test.mjs\n"), "{text}");
    assert!(
        text.contains("static misses: 1\n  module src/computed.mjs\n"),
        "{text}"
    );
    assert!(!text.contains("selection task"), "{text}");
}

#[test]
fn audit_report_has_no_task_field() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_json(repo.path(), "test/lazy.test.mjs");
    let data = report["data"].as_object().expect("data object");
    assert!(!data.contains_key("task"), "{data:?}");
}

#[test]
fn audit_rejects_the_task_flag() {
    let repo = committed_repo(BARREL_SOURCES);
    let with_flag = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--task",
            "typecheck",
            "--",
            "node",
            "--test",
            "test/lazy.test.mjs",
        ],
    );
    assert_ne!(with_flag.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&with_flag.stderr);
    assert!(stderr.contains("unexpected argument '--task'"), "{stderr}");
    let without_flag = audit_json(repo.path(), "test/lazy.test.mjs");
    assert_eq!(without_flag["ok"], true);
}

fn envelope_keys(value: &serde_json::Value) -> Vec<String> {
    soll_core::json::sorted_entries(value.as_object().expect("object"))
        .into_iter()
        .map(|(key, _)| key.clone())
        .collect()
}

#[test]
fn audit_envelope_has_the_keys_of_the_affected_envelope() {
    let repo = committed_repo(BARREL_SOURCES);
    let audit = audit_json(repo.path(), "test/lazy.test.mjs");
    let affected = envelope(&soll(repo.path(), &["affected", "--changed", "src/a.mjs"]));
    assert_eq!(affected["ok"], true);
    assert_eq!(envelope_keys(&audit), envelope_keys(&affected));
}

#[test]
fn audit_failure_envelope_has_the_keys_of_the_affected_envelope() {
    let repo = committed_repo(BARREL_SOURCES);
    let affected = envelope(&soll(repo.path(), &["affected", "--changed", "src/a.mjs"]));
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/missing.test.mjs",
            "--json",
            "--",
            "node",
            "--version",
        ],
    );
    let failure = envelope(&output);
    assert_eq!(failure["ok"], false);
    assert_eq!(failure["errors"][0]["code"], "AUDIT_FAILED");
    assert_eq!(envelope_keys(&failure), envelope_keys(&affected));
}

const GENERATED_SOLL_TOML: &str = "[resolve]\nfile-relative = true\nworkspaces = false\npackage-manager = false\n\n[analysis]\nbarrels = true\n\n[plugins.generated]\nfiles = [\"dist/*.mjs\"]\n";

const GENERATED_SOURCES: &[(&str, &str)] = &[
    ("soll.toml", GENERATED_SOLL_TOML),
    ("package.json", PACKAGE_JSON),
    ("src/entry.mjs", "export const entry = 5;\n"),
    (
        "dist/bundle.mjs",
        "// @soll-generated\n// @soll-source src/entry.mjs\n// @soll-hash 0000\n// @end-soll-generated\nimport fs from \"node:fs\";\nimport path from \"node:path\";\n\nconst name = [\"entry\", \"mjs\"].join(\".\");\n\nexport const bundled = fs.readFileSync(path.join(process.cwd(), \"src\", name), \"utf8\").length;\n",
    ),
    (
        "test/bundle.test.mjs",
        "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport { bundled } from \"../dist/bundle.mjs\";\n\ntest(\"bundle\", () => {\n  assert.ok(bundled > 0);\n});\n",
    ),
];

#[test]
fn audit_follows_the_sources_that_a_configured_generated_file_names() {
    let repo = committed_repo(GENERATED_SOURCES);
    let report = audit_json(repo.path(), "test/bundle.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(miss_paths(&report), Vec::<String>::new());
}

fn audit_with_tmpdir(root: &Path, test: &str, tmpdir_name: &str) -> serde_json::Value {
    let parent = TempDir::new().expect("create temp dir");
    let tmpdir = parent.path().join(tmpdir_name);
    std::fs::create_dir(&tmpdir).expect("create TMPDIR");
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "audit", "--test", test, "--json", "--", "node", "--test", test,
        ])
        .current_dir(root)
        .env("TMPDIR", &tmpdir)
        .output()
        .expect("spawn soll binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    envelope(&output)
}

#[test]
fn audit_loads_the_tracer_from_a_tmpdir_with_non_ascii_characters() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_with_tmpdir(
        repo.path(),
        "test/lazy.test.mjs",
        "t\u{e9}mp-\u{fc}-\u{65e5}\u{672c}",
    );
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(
        strings(&report["data"]["overSelections"]),
        vec!["src/lazy.mjs"]
    );
}

#[test]
fn audit_loads_the_tracer_from_a_tmpdir_with_url_special_characters() {
    let repo = committed_repo(BARREL_SOURCES);
    let report = audit_with_tmpdir(
        repo.path(),
        "test/lazy.test.mjs",
        "tmp with space #1 %41 ?x",
    );
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(
        strings(&report["data"]["overSelections"]),
        vec!["src/lazy.mjs"]
    );
}

const PRELOAD_SOURCES: &[(&str, &str)] = &[
    ("soll.toml", SOLL_TOML),
    ("package.json", PACKAGE_JSON),
    (
        "test/a.test.mjs",
        "import test from \"node:test\";\n\ntest(\"a\", () => {});\n",
    ),
    (
        "test/setup.cjs",
        "const fs = require('node:fs');\nfs.readFileSync(__dirname + '/../src/fixture.json');\nrequire('../src/dep.cjs');\n",
    ),
    ("src/fixture.json", "{}\n"),
    ("src/dep.cjs", "module.exports = 1;\n"),
];

const PRELOAD_MISSES: [&str; 3] = ["src/dep.cjs", "src/fixture.json", "test/setup.cjs"];

fn audit_preload(command: &[&str], node_options: Option<&str>) -> Vec<String> {
    let repo = committed_repo(PRELOAD_SOURCES);
    let mut args = vec!["audit", "--test", "test/a.test.mjs", "--json", "--"];
    args.extend_from_slice(command);
    let mut run = Command::new(env!("CARGO_BIN_EXE_soll"));
    run.args(args).current_dir(repo.path());
    if let Some(options) = node_options {
        run.env("NODE_OPTIONS", options);
    }
    let output = run.output().expect("spawn soll binary");
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut paths = miss_paths(&envelope(&output));
    paths.sort();
    paths
}

#[test]
fn audit_traces_a_preload_that_the_command_names_with_import() {
    let paths = audit_preload(
        &[
            "node",
            "--import",
            "./test/setup.cjs",
            "--test",
            "test/a.test.mjs",
        ],
        None,
    );
    assert_eq!(paths, PRELOAD_MISSES);
}

#[test]
fn audit_traces_a_preload_that_the_command_names_with_require() {
    let paths = audit_preload(
        &[
            "node",
            "--require",
            "./test/setup.cjs",
            "--test",
            "test/a.test.mjs",
        ],
        None,
    );
    assert_eq!(paths, PRELOAD_MISSES);
}

#[test]
fn audit_traces_a_preload_that_node_options_names_with_require() {
    let paths = audit_preload(
        &["node", "--test", "test/a.test.mjs"],
        Some("--require ./test/setup.cjs"),
    );
    assert_eq!(paths, PRELOAD_MISSES);
}

const SYMLINK_TEST: &str = "import test from \"node:test\";\nimport fs from \"node:fs\";\n\ntest(\"link\", () => {\n  fs.readFileSync(new URL(\"../node_modules/lib/data.json\", import.meta.url));\n  try {\n    fs.readFileSync(new URL(\"../node_modules/lib/missing.json\", import.meta.url));\n  } catch {}\n});\n";

fn repo_with_workspace_symlink() -> TempDir {
    let repo = committed_repo(&[
        ("soll.toml", SOLL_TOML),
        ("package.json", PACKAGE_JSON),
        (".gitignore", "node_modules\n"),
        ("test/link.test.mjs", SYMLINK_TEST),
        ("packages/lib/data.json", "{}\n"),
    ]);
    std::fs::create_dir_all(repo.path().join("node_modules")).unwrap();
    std::os::unix::fs::symlink("../packages/lib", repo.path().join("node_modules/lib")).unwrap();
    repo
}

#[test]
fn audit_keeps_a_read_through_a_workspace_symlink_at_its_real_path() {
    let repo = repo_with_workspace_symlink();
    let report = audit_json(repo.path(), "test/link.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(
        miss_paths(&report),
        vec!["packages/lib/data.json", "packages/lib/missing.json"]
    );
    assert_eq!(miss_classes(&report), vec!["data", "data"]);
}

const WRAPPER_SETUP: &str = "globalThis.setupRan = true;\n";

fn wrapper_script(shell: &str) -> String {
    format!(
        "const {{ spawnSync }} = require(\"node:child_process\");\nconst child = spawnSync(\"sh\", [\"-c\", {shell:?}], {{ stdio: \"inherit\" }});\nprocess.exit(child.status ?? 1);\n"
    )
}

fn repo_with_wrapper(shell: &str) -> TempDir {
    let wrapper = wrapper_script(shell);
    let mut sources: Vec<(&str, &str)> = BARREL_SOURCES.to_vec();
    sources.push(("test/setup.cjs", WRAPPER_SETUP));
    sources.push(("wrapper.cjs", &wrapper));
    committed_repo(&sources)
}

fn audit_wrapper(repo: &Path) -> Output {
    soll(
        repo,
        &[
            "audit",
            "--test",
            "test/lazy.test.mjs",
            "--",
            "node",
            "wrapper.cjs",
        ],
    )
}

const UNTRACED_CHILD: &str =
    "NODE_OPTIONS=--no-warnings node --require ./test/setup.cjs --test test/lazy.test.mjs";

const TRACED_CHILD: &str =
    "NODE_OPTIONS=\"$NODE_OPTIONS --no-warnings\" node --require ./test/setup.cjs --test test/lazy.test.mjs";

#[test]
fn audit_exits_non_zero_when_the_child_of_a_traced_parent_replaces_node_options() {
    let repo = repo_with_wrapper(UNTRACED_CHILD);
    let output = audit_wrapper(repo.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("no module or read record of the test file test/lazy.test.mjs"),
        "{stderr}"
    );
}

#[test]
fn audit_exits_non_zero_when_a_refused_node_runs_behind_a_traced_parent() {
    let repo = repo_with_wrapper(UNTRACED_CHILD);
    let node = spoofed_node(repo.path(), "20.19.5");
    let shell = format!(
        "NODE_OPTIONS=--no-warnings {} --test test/lazy.test.mjs",
        node.to_string_lossy()
    );
    std::fs::write(repo.path().join("wrapper.cjs"), wrapper_script(&shell)).unwrap();
    let output = audit_wrapper(repo.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("no module or read record of the test file test/lazy.test.mjs"),
        "{stderr}"
    );
}

#[test]
fn audit_accepts_a_child_of_a_traced_parent_that_keeps_the_tracer() {
    let repo = repo_with_wrapper(TRACED_CHILD);
    let output = audit_wrapper(repo.path());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(!stderr.contains("no module or read record"), "{stderr}");
}

const SYMLINK_JSON_TEST: &str = "import test from \"node:test\";\nimport fs from \"node:fs\";\n\ntest(\"active\", () => {\n  fs.readFileSync(new URL(\"../src/active.json\", import.meta.url));\n});\n";

#[test]
fn audit_reports_the_symlink_path_and_its_real_path_of_a_traced_read() {
    let repo = committed_repo(&[
        ("soll.toml", SOLL_TOML),
        ("package.json", PACKAGE_JSON),
        ("test/active.test.mjs", SYMLINK_JSON_TEST),
        ("src/variant-a.json", "{}\n"),
    ]);
    std::os::unix::fs::symlink("variant-a.json", repo.path().join("src/active.json")).unwrap();
    let report = audit_json(repo.path(), "test/active.test.mjs");
    assert_eq!(report["data"]["exitCode"], 0);
    assert_eq!(
        miss_paths(&report),
        vec!["src/active.json", "src/variant-a.json"]
    );
}

#[test]
fn audit_accepts_a_symlinked_test_file_that_node_records_at_its_real_path() {
    let repo = committed_repo(&[
        ("soll.toml", SOLL_TOML),
        ("package.json", PACKAGE_JSON),
        ("src/a.mjs", "export const a = 1;\n"),
        (
            "test/a.test.mjs",
            "import test from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport { a } from \"../src/a.mjs\";\n\ntest(\"a\", () => {\n  assert.equal(a, 1);\n});\n",
        ),
    ]);
    std::os::unix::fs::symlink("a.test.mjs", repo.path().join("test/link.test.mjs")).unwrap();
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "-m", "link"]);
    let output = soll(
        repo.path(),
        &[
            "audit",
            "--test",
            "test/link.test.mjs",
            "--",
            "node",
            "--test",
            "test/link.test.mjs",
        ],
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(!stderr.contains("no module or read record"), "{stderr}");
}
