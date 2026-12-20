use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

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

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn init_repo_with_a_workflow() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write_file(
        root,
        ".github/workflows/ci.yml",
        "name: ci\non: [push]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo test\n",
    );
    write_file(root, "src/a.ts", "export const a = 1;\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn stdout_of_soll(root: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert!(
        !stdout.is_empty(),
        "soll printed nothing: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

#[allow(clippy::disallowed_methods)]
fn with_sorted_keys(stdout: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(stdout)
        .unwrap_or_else(|e| panic!("soll output was not valid JSON: {e}\nstdout: {stdout}"));
    value.sort_all_objects();
    serde_json::to_string(&value).unwrap()
}

#[test]
fn a_plugin_projection_prints_its_envelope_with_sorted_keys() {
    let dir = init_repo_with_a_workflow();
    let stdout = stdout_of_soll(dir.path(), &["affected", "gha", "--changed", "src/a.ts"]);

    assert_eq!(stdout, with_sorted_keys(&stdout));
}

#[allow(clippy::disallowed_methods)]
fn assert_keys_sorted_at_each_level(value: &serde_json::Value, location: &str) {
    match value {
        serde_json::Value::Object(map) => {
            let keys: Vec<&String> = map.keys().collect();
            let mut sorted = keys.clone();
            sorted.sort();
            assert_eq!(keys, sorted, "keys of {location} are not sorted");
            for (key, child) in map {
                assert_keys_sorted_at_each_level(child, &format!("{location}.{key}"));
            }
        }
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                assert_keys_sorted_at_each_level(item, &format!("{location}[{index}]"));
            }
        }
        _ => {}
    }
}

#[allow(clippy::disallowed_methods)]
fn without_timing(stdout: &str) -> String {
    let mut value: serde_json::Value = serde_json::from_str(stdout)
        .unwrap_or_else(|e| panic!("soll output was not valid JSON: {e}\nstdout: {stdout}"));
    value.as_object_mut().unwrap().remove("timing");
    serde_json::to_string(&value).unwrap()
}

#[test]
fn affected_prints_the_same_bytes_with_sorted_keys_on_each_run() {
    let dir = init_repo_with_a_workflow();
    let stdouts: Vec<String> = (0..8)
        .map(|_| stdout_of_soll(dir.path(), &["affected", "--changed", "src/a.ts"]))
        .collect();

    for stdout in &stdouts {
        let value: serde_json::Value = serde_json::from_str(stdout).unwrap();
        assert_keys_sorted_at_each_level(&value, "$");
    }
    let first = without_timing(&stdouts[0]);
    for stdout in &stdouts[1..] {
        assert_eq!(without_timing(stdout), first);
    }
}
