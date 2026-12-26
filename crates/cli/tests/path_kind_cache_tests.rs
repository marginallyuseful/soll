use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const READER: &str = "import { readFileSync } from \"node:fs\";\nexport const DATA = readFileSync(\"fixtures/data.json\", \"utf8\");\n";
const JEST_CONFIG: &str = "module.exports = { testMatch: [\"**/*.test.js\"] };\n";
const VITEST_CONFIG: &str = "export default { test: { include: [\"**/*.test.ts\"] } };\n";
const DATA: &str = "fixtures/data.json";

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

fn commit(root: &Path, message: &str) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", message]);
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        write(repository.path(), path, content);
    }
    git(repository.path(), &["init", "--quiet"]);
    commit(repository.path(), "first");
    repository
}

fn affected(root: &Path, changed: &str, extra: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .args(extra)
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

fn warm_then_added(
    base: &[(&str, &str)],
    primed: &str,
    added: (&str, &str),
    changed: &str,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let repository = repository(base);
    affected(repository.path(), primed, &[]);
    write(repository.path(), added.0, added.1);
    commit(repository.path(), "second");
    let warm = affected(repository.path(), changed, &[]);
    let fresh = affected(repository.path(), changed, &["--no-cache"]);
    (warm, fresh)
}

fn warm_then_renamed(
    base: &[(&str, &str)],
    from: &str,
    to: &str,
    changed: &str,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let repository = repository(base);
    affected(repository.path(), from, &[]);
    let target = repository.path().join(to);
    std::fs::create_dir_all(target.parent().expect("a parent directory")).expect("directories");
    std::fs::rename(repository.path().join(from), target).expect("a rename");
    commit(repository.path(), "rename");
    let warm = affected(repository.path(), changed, &[]);
    let fresh = affected(repository.path(), changed, &["--no-cache"]);
    (warm, fresh)
}

fn assert_selects(selected: &(BTreeSet<String>, BTreeSet<String>), test: &str) {
    assert!(
        selected.1.contains(test),
        "a fresh run does not select {test}: {:?}",
        selected.1
    );
    assert!(
        selected.0.contains(test),
        "a warm run does not select {test}; fresh: {:?}; warm: {:?}",
        selected.1,
        selected.0
    );
}

fn assert_does_not_select(selected: &(BTreeSet<String>, BTreeSet<String>), file: &str) {
    assert!(
        !selected.1.contains(file),
        "a fresh run selects {file}: {:?}",
        selected.1
    );
    assert!(
        !selected.0.contains(file),
        "a warm run selects {file}; fresh: {:?}; warm: {:?}",
        selected.1,
        selected.0
    );
}

const JEST_BASE: [(&str, &str); 2] = [
    ("tools/settings.js", JEST_CONFIG),
    ("pkg/a.test.js", "test(\"a\", () => {});\n"),
];

#[test]
fn path_kind_jest_config_name_selects_tests_after_a_plain_name_with_the_same_content() {
    let selected = warm_then_added(
        &JEST_BASE,
        "tools/settings.js",
        ("pkg/jest.config.js", JEST_CONFIG),
        "pkg/jest.config.js",
    );
    assert_selects(&selected, "pkg/a.test.js");
}

#[test]
fn path_kind_renamed_to_jest_config_selects_tests() {
    let base = [
        ("pkg/settings.js", JEST_CONFIG),
        ("pkg/a.test.js", "test(\"a\", () => {});\n"),
    ];
    let selected = warm_then_renamed(
        &base,
        "pkg/settings.js",
        "pkg/jest.config.js",
        "pkg/jest.config.js",
    );
    assert_selects(&selected, "pkg/a.test.js");
}

#[test]
fn path_kind_vitest_config_name_selects_tests_after_a_plain_name_with_the_same_content() {
    let base = [
        ("tools/settings.ts", VITEST_CONFIG),
        (
            "pkg/a.test.ts",
            "import { it } from \"vitest\";\nit(\"a\", () => {});\n",
        ),
    ];
    let selected = warm_then_added(
        &base,
        "tools/settings.ts",
        ("pkg/vitest.config.ts", VITEST_CONFIG),
        "pkg/vitest.config.ts",
    );
    assert_selects(&selected, "pkg/a.test.ts");
}

#[test]
fn path_kind_test_name_reads_inputs_after_a_source_name_with_the_same_content() {
    let base = [("src/reader.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_added(
        &base,
        "src/reader.ts",
        ("test/reader.test.ts", READER),
        DATA,
    );
    assert_selects(&selected, "test/reader.test.ts");
}

#[test]
fn path_kind_spec_name_reads_inputs_after_a_source_name_with_the_same_content() {
    let base = [("src/reader.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_added(&base, "src/reader.ts", ("src/reader.spec.ts", READER), DATA);
    assert_selects(&selected, "src/reader.spec.ts");
}

#[test]
fn path_kind_tests_folder_reads_inputs_after_a_source_folder_with_the_same_content() {
    let base = [("src/reader.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_added(
        &base,
        "src/reader.ts",
        ("src/__tests__/reader.ts", READER),
        DATA,
    );
    assert_selects(&selected, "src/__tests__/reader.ts");
}

#[test]
fn path_kind_renamed_to_a_test_name_reads_inputs() {
    let base = [("src/reader.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_renamed(&base, "src/reader.ts", "src/reader.test.ts", DATA);
    assert_selects(&selected, "src/reader.test.ts");
}

#[test]
fn path_kind_source_name_after_a_test_name_with_the_same_content_reads_no_inputs() {
    let base = [("src/reader.test.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_added(&base, "src/reader.test.ts", ("lib/reader.ts", READER), DATA);
    assert_does_not_select(&selected, "lib/reader.ts");
}

#[test]
fn path_kind_renamed_to_a_source_name_reads_no_inputs() {
    let base = [("src/reader.test.ts", READER), (DATA, "{}\n")];
    let selected = warm_then_renamed(&base, "src/reader.test.ts", "src/reader.ts", DATA);
    assert_does_not_select(&selected, "src/reader.ts");
}

#[test]
fn path_kind_control_two_test_names_with_the_same_content_both_read_inputs() {
    let base = [
        ("a/reader.test.ts", READER),
        ("b/reader.test.ts", READER),
        (DATA, "{}\n"),
    ];
    let repository = repository(&base);
    affected(repository.path(), "a/reader.test.ts", &[]);
    let warm = affected(repository.path(), DATA, &[]);
    assert!(warm.contains("a/reader.test.ts"), "{warm:?}");
    assert!(warm.contains("b/reader.test.ts"), "{warm:?}");
}

#[test]
fn path_kind_control_two_source_names_with_the_same_content_read_no_inputs() {
    let base = [
        ("a/reader.ts", READER),
        ("b/reader.ts", READER),
        (DATA, "{}\n"),
    ];
    let repository = repository(&base);
    affected(repository.path(), "a/reader.ts", &[]);
    let warm = affected(repository.path(), DATA, &[]);
    assert!(!warm.contains("a/reader.ts"), "{warm:?}");
    assert!(!warm.contains("b/reader.ts"), "{warm:?}");
}

#[test]
fn path_kind_control_two_jest_config_names_with_the_same_content_both_select_tests() {
    let base = [
        ("a/jest.config.js", JEST_CONFIG),
        ("b/jest.config.js", JEST_CONFIG),
        ("a/x.test.js", "test(\"x\", () => {});\n"),
        ("b/y.test.js", "test(\"y\", () => {});\n"),
    ];
    let repository = repository(&base);
    affected(repository.path(), "a/jest.config.js", &[]);
    let a = affected(repository.path(), "a/jest.config.js", &[]);
    let b = affected(repository.path(), "b/jest.config.js", &[]);
    assert!(a.contains("a/x.test.js"), "{a:?}");
    assert!(b.contains("b/y.test.js"), "{b:?}");
}
