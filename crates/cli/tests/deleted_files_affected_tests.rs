use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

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

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent directory")).expect("directories");
    std::fs::write(path, content).expect("a fixture file");
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        write_file(repository.path(), path, content);
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn commit_deletion(root: &Path, paths: &[&str]) {
    for path in paths {
        git(root, &["rm", "--quiet", path]);
    }
    git(root, &["commit", "--quiet", "-m", "delete"]);
}

fn soll_affected(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn files_of(envelope: &Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {envelope}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_string()).collect()
}

fn selected_since_head_parent(root: &Path, task: &str, extra: &[&str]) -> BTreeSet<String> {
    let mut args = vec!["--base", "HEAD~1", "--task", task];
    args.extend_from_slice(extra);
    files_of(&soll_affected(root, &args))
}

fn assert_selected_since_head_parent(root: &Path, expected: &[&str]) {
    for task in ["test", "typecheck"] {
        for extra in [&[][..], &["--no-cache"][..]] {
            let files = selected_since_head_parent(root, task, extra);
            assert_eq!(files, set(expected), "task {task}, flags {extra:?}");
        }
    }
}

const RELATIVE_FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("src/b.ts", "export const x = 1;\n"),
    (
        "src/a.ts",
        "import { x } from \"./b.js\";\nexport const y = x;\n",
    ),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
    ("src/unused.ts", "export const unused = 1;\n"),
    ("src/other.ts", "export const other = 2;\n"),
    (
        "test/other.test.ts",
        "import { other } from \"../src/other.js\";\nconsole.log(other);\n",
    ),
];

#[test]
fn a_deleted_file_selects_the_files_that_import_it_by_a_relative_path() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    assert_selected_since_head_parent(root.path(), &["src/a.ts", "test/a.test.ts"]);
}

#[test]
fn a_deleted_file_with_no_importer_selects_no_test() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/unused.ts"]);
    assert_selected_since_head_parent(root.path(), &[]);
}

#[test]
fn a_deleted_file_does_not_select_a_test_of_another_module() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(!files.contains("test/other.test.ts"), "selected: {files:?}");
}

#[test]
fn a_deleted_file_that_nothing_imports_raises_no_error() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/unused.ts"]);
    let envelope = soll_affected(root.path(), &["--base", "HEAD~1", "--task", "test"]);
    assert_eq!(envelope["errors"], Value::Array(Vec::new()));
}

#[test]
fn a_deleted_file_selects_importers_through_a_tsconfig_path_alias() {
    let root = repository(&[
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"@lib/*":["src/lib/*"]}}}"#,
        ),
        ("src/lib/b.ts", "export const x = 1;\n"),
        (
            "src/a.ts",
            "import { x } from \"@lib/b\";\nexport const y = x;\n",
        ),
        (
            "test/a.test.ts",
            "import { y } from \"../src/a\";\nconsole.log(y);\n",
        ),
        ("test/other.test.ts", "console.log(1);\n"),
    ]);
    commit_deletion(root.path(), &["src/lib/b.ts"]);
    assert_selected_since_head_parent(root.path(), &["src/a.ts", "test/a.test.ts"]);
}

#[test]
fn a_deleted_file_selects_importers_through_a_workspace_package_subpath() {
    let root = repository(&[
        (
            "package.json",
            r#"{"name":"acme","private":true,"workspaces":["packages/*"]}"#,
        ),
        (
            "packages/lib/package.json",
            r#"{"name":"@acme/lib","version":"1.0.0"}"#,
        ),
        ("packages/lib/src/util.ts", "export const util = 1;\n"),
        ("packages/lib/src/keep.ts", "export const keep = 1;\n"),
        (
            "packages/app/package.json",
            r#"{"name":"@acme/app","version":"1.0.0","dependencies":{"@acme/lib":"1.0.0"}}"#,
        ),
        (
            "packages/app/src/main.ts",
            "import { util } from \"@acme/lib/src/util\";\nexport const m = util;\n",
        ),
        (
            "packages/app/test/main.test.ts",
            "import { m } from \"../src/main\";\nconsole.log(m);\n",
        ),
        (
            "packages/app/test/keep.test.ts",
            "import { keep } from \"@acme/lib/src/keep\";\nconsole.log(keep);\n",
        ),
    ]);
    commit_deletion(root.path(), &["packages/lib/src/util.ts"]);
    assert_selected_since_head_parent(
        root.path(),
        &["packages/app/src/main.ts", "packages/app/test/main.test.ts"],
    );
}

#[test]
fn a_deleted_python_module_selects_the_tests_that_import_it() {
    let root = repository(&[
        ("pkg/__init__.py", ""),
        ("pkg/mod.py", "def value():\n    return 1\n"),
        ("pkg/other.py", "OTHER = 2\n"),
        (
            "tests/test_direct.py",
            "from pkg.mod import value\n\n\ndef test_value():\n    assert value() == 1\n",
        ),
        (
            "tests/test_module.py",
            "from pkg import mod\n\n\ndef test_value():\n    assert mod.value() == 1\n",
        ),
        (
            "tests/test_other.py",
            "from pkg import other\n\n\ndef test_other():\n    assert other.OTHER == 2\n",
        ),
    ]);
    commit_deletion(root.path(), &["pkg/mod.py"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(
        files.contains("tests/test_direct.py"),
        "selected: {files:?}"
    );
    assert!(
        files.contains("tests/test_module.py"),
        "selected: {files:?}"
    );
    assert!(
        !files.contains("tests/test_other.py"),
        "selected: {files:?}"
    );
    assert!(!files.contains("pkg/mod.py"), "selected: {files:?}");
}

const DATA_TEST: &str = r#"import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

it("reads the data", () => {
  expect(readFileSync(join(process.cwd(), "fixtures", "data.json"), "utf8")).toContain("kit");
});
"#;

const LISTING_TEST: &str = r#"import { readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

it("lists the fixtures", () => {
  expect(readdirSync(join(process.cwd(), "listed")).length).toBeGreaterThan(0);
});
"#;

const DATA_FILES: &[(&str, &str)] = &[
    ("fixtures/data.json", "{ \"kit\": true }\n"),
    ("fixtures/keep.json", "{ \"keep\": true }\n"),
    ("listed/one.json", "{ \"one\": 1 }\n"),
    ("listed/two.json", "{ \"two\": 2 }\n"),
    ("test/data.test.ts", DATA_TEST),
    ("test/listing.test.ts", LISTING_TEST),
    ("test/plain.test.ts", "console.log(1);\n"),
];

#[test]
fn a_deleted_data_file_selects_the_test_that_reads_it() {
    let root = repository(DATA_FILES);
    commit_deletion(root.path(), &["fixtures/data.json"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(files.contains("test/data.test.ts"), "selected: {files:?}");
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
    assert!(!files.contains("fixtures/data.json"), "selected: {files:?}");
}

#[test]
fn a_deleted_file_in_a_listed_directory_selects_the_test_that_lists_it() {
    let root = repository(DATA_FILES);
    commit_deletion(root.path(), &["listed/two.json"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(
        files.contains("test/listing.test.ts"),
        "selected: {files:?}"
    );
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
    assert!(!files.contains("test/data.test.ts"), "selected: {files:?}");
}

#[test]
fn a_renamed_file_selects_the_files_that_import_the_old_path() {
    let root = repository(RELATIVE_FILES);
    git(root.path(), &["mv", "src/b.ts", "src/renamed.ts"]);
    git(root.path(), &["commit", "--quiet", "-m", "rename"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(files.contains("src/a.ts"), "selected: {files:?}");
    assert!(files.contains("test/a.test.ts"), "selected: {files:?}");
    assert!(files.contains("src/renamed.ts"), "selected: {files:?}");
    assert!(!files.contains("src/b.ts"), "selected: {files:?}");
    assert!(!files.contains("test/other.test.ts"), "selected: {files:?}");
}

#[test]
fn a_staged_deletion_passed_with_changed_selects_the_importers() {
    let root = repository(RELATIVE_FILES);
    git(root.path(), &["rm", "--quiet", "src/b.ts"]);
    for task in ["test", "typecheck"] {
        let files = files_of(&soll_affected(
            root.path(),
            &["--changed", "src/b.ts", "--task", task],
        ));
        assert_eq!(files, set(&["src/a.ts", "test/a.test.ts"]), "task {task}");
    }
}

#[test]
fn an_unstaged_deletion_passed_with_changed_selects_the_importers() {
    let root = repository(RELATIVE_FILES);
    std::fs::remove_file(root.path().join("src/b.ts")).expect("the file is removed");
    for task in ["test", "typecheck"] {
        let files = files_of(&soll_affected(
            root.path(),
            &["--changed", "src/b.ts", "--task", task],
        ));
        assert_eq!(files, set(&["src/a.ts", "test/a.test.ts"]), "task {task}");
    }
}

#[test]
fn a_committed_deletion_passed_with_changed_and_no_base_selects_the_importers() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    let files = files_of(&soll_affected(
        root.path(),
        &["--changed", "src/b.ts", "--task", "test"],
    ));
    assert_eq!(files, set(&["src/a.ts", "test/a.test.ts"]));
}

#[test]
fn a_changed_path_that_never_existed_keeps_the_not_in_graph_error() {
    let root = repository(RELATIVE_FILES);
    let envelope = soll_affected(
        root.path(),
        &["--changed", "src/ghost.ts", "--task", "test"],
    );
    let errors = envelope["errors"].to_string();
    assert!(
        errors.contains("changed file not in graph"),
        "errors: {errors}"
    );
}

#[test]
fn deleting_every_file_of_a_listed_directory_selects_the_test_that_lists_it() {
    let root = repository(DATA_FILES);
    commit_deletion(root.path(), &["listed/one.json", "listed/two.json"]);
    let files = selected_since_head_parent(root.path(), "test", &[]);
    assert!(
        files.contains("test/listing.test.ts"),
        "selected: {files:?}"
    );
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
}

#[test]
fn a_deleted_file_in_a_listed_directory_passed_with_changed_selects_the_test_that_lists_it() {
    let root = repository(DATA_FILES);
    git(root.path(), &["rm", "--quiet", "listed/two.json"]);
    let files = files_of(&soll_affected(
        root.path(),
        &["--changed", "listed/two.json", "--task", "test"],
    ));
    assert!(
        files.contains("test/listing.test.ts"),
        "selected: {files:?}"
    );
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
}

#[test]
fn a_deleted_workspace_package_selects_the_files_that_import_it() {
    let root = repository(&[
        (
            "package.json",
            r#"{"name":"acme","private":true,"workspaces":["packages/*"]}"#,
        ),
        (
            "packages/lib/package.json",
            r#"{"name":"@acme/lib","version":"1.0.0"}"#,
        ),
        ("packages/lib/src/util.ts", "export const util = 1;\n"),
        (
            "packages/app/package.json",
            r#"{"name":"@acme/app","version":"1.0.0","dependencies":{"@acme/lib":"1.0.0"}}"#,
        ),
        (
            "packages/app/src/main.ts",
            "import { util } from \"@acme/lib/src/util\";\nexport const m = util;\n",
        ),
        (
            "packages/app/test/main.test.ts",
            "import { m } from \"../src/main\";\nconsole.log(m);\n",
        ),
        ("packages/app/test/plain.test.ts", "console.log(1);\n"),
    ]);
    git(root.path(), &["rm", "--quiet", "-r", "packages/lib"]);
    git(
        root.path(),
        &["commit", "--quiet", "-m", "delete the package"],
    );
    for task in ["test", "typecheck"] {
        let files = selected_since_head_parent(root.path(), task, &[]);
        assert!(
            files.contains("packages/app/test/main.test.ts"),
            "task {task}, selected: {files:?}"
        );
        assert!(
            !files.contains("packages/app/test/plain.test.ts"),
            "task {task}, selected: {files:?}"
        );
    }
}

#[test]
fn a_deletion_query_leaves_the_cache_of_the_head_commit_unchanged() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    for _ in 0..2 {
        selected_since_head_parent(root.path(), "test", &[]);
    }
    let counts = |extra: &[&str]| {
        let mut args = vec!["--changed", "src/a.ts", "--task", "test"];
        args.extend_from_slice(extra);
        let envelope = soll_affected(root.path(), &args);
        (
            files_of(&envelope),
            envelope["data"]["nodeCount"].clone(),
            envelope["data"]["edgeCount"].clone(),
        )
    };
    let fresh = counts(&["--no-cache"]);
    assert_eq!(counts(&[]), fresh);
    assert_eq!(counts(&[]), fresh);
}

#[test]
fn a_deleted_file_without_content_in_the_revision_selects_its_importers_and_says_why() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    let envelope = soll_affected(
        root.path(),
        &["--changed", "src/b.ts", "--task", "typecheck"],
    );
    assert_eq!(files_of(&envelope), set(&["src/a.ts", "test/a.test.ts"]));
    let warnings = envelope["warnings"].to_string();
    assert!(
        warnings.contains("DELETED_FILE_NOT_IN_REVISION") && warnings.contains("src/b.ts"),
        "warnings: {warnings}"
    );
}

#[test]
fn a_deleted_file_with_content_in_the_revision_raises_no_warning() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    let envelope = soll_affected(root.path(), &["--base", "HEAD~1", "--task", "test"]);
    assert!(envelope["warnings"].is_null(), "envelope: {envelope}");
}

#[test]
fn a_deleted_file_passed_with_changed_and_a_base_reads_the_base_content() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/b.ts"]);
    let envelope = soll_affected(
        root.path(),
        &[
            "--changed",
            "src/b.ts",
            "--base",
            "HEAD~1",
            "--task",
            "test",
        ],
    );
    assert_eq!(files_of(&envelope), set(&["src/a.ts", "test/a.test.ts"]));
    assert!(envelope["warnings"].is_null(), "envelope: {envelope}");
}

fn soll_affected_with_status(root: &Path, args: &[&str]) -> (Value, Option<i32>) {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("affected")
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    (envelope, output.status.code())
}

fn selected_with_changed(root: &Path, changed: &str) -> BTreeSet<String> {
    files_of(&soll_affected(
        root,
        &["--changed", changed, "--task", "test"],
    ))
}

#[test]
fn an_edited_file_selects_the_files_that_import_it_by_a_relative_path() {
    let root = repository(RELATIVE_FILES);
    write_file(root.path(), "src/b.ts", "export const x = 2;\n");
    let files = selected_with_changed(root.path(), "src/b.ts");
    assert_eq!(files, set(&["src/a.ts", "src/b.ts", "test/a.test.ts"]));
}

const TEST_FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("src/a.ts", "export const y = 1;\n"),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nexport const shared = y;\nconsole.log(y);\n",
    ),
    (
        "test/b.test.ts",
        "import { shared } from \"./a.test.js\";\nconsole.log(shared);\n",
    ),
    (
        "test/leaf.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
];

#[test]
fn a_deleted_test_file_selects_the_test_that_imports_it() {
    let root = repository(TEST_FILES);
    commit_deletion(root.path(), &["test/a.test.ts"]);
    for task in ["test", "typecheck"] {
        let files = selected_since_head_parent(root.path(), task, &[]);
        assert_eq!(files, set(&["test/b.test.ts"]), "task {task}");
    }
}

#[test]
fn a_staged_deleted_test_file_passed_with_changed_selects_the_test_that_imports_it() {
    let root = repository(TEST_FILES);
    git(root.path(), &["rm", "--quiet", "test/a.test.ts"]);
    let envelope = soll_affected(
        root.path(),
        &["--changed", "test/a.test.ts", "--task", "test"],
    );
    assert_eq!(files_of(&envelope), set(&["test/b.test.ts"]));
    assert_eq!(envelope["errors"], Value::Array(Vec::new()));
}

#[test]
fn a_deleted_test_file_that_nothing_imports_selects_no_file_and_raises_no_error() {
    let root = repository(TEST_FILES);
    commit_deletion(root.path(), &["test/leaf.test.ts"]);
    let envelope = soll_affected(root.path(), &["--base", "HEAD~1", "--task", "test"]);
    assert_eq!(files_of(&envelope), set(&[]));
    assert_eq!(envelope["errors"], Value::Array(Vec::new()));
}

const BARREL_FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("src/lib/b.ts", "export const x = 1;\n"),
    ("src/lib/c.ts", "export const z = 3;\n"),
    (
        "src/lib/index.ts",
        "export { x } from \"./b.js\";\nexport * from \"./c.js\";\n",
    ),
    (
        "src/a.ts",
        "import { x } from \"./lib/index.js\";\nexport const y = x;\n",
    ),
    (
        "src/d.ts",
        "import { z } from \"./lib\";\nexport const w = z;\n",
    ),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
    (
        "test/d.test.ts",
        "import { w } from \"../src/d.js\";\nconsole.log(w);\n",
    ),
    ("src/other.ts", "export const other = 2;\n"),
    (
        "test/other.test.ts",
        "import { other } from \"../src/other.js\";\nconsole.log(other);\n",
    ),
];

const BARREL_SELECTION: &[&str] = &["src/a.ts", "src/d.ts", "test/a.test.ts", "test/d.test.ts"];

#[test]
fn a_deleted_barrel_selects_its_importers_and_their_tests() {
    let root = repository(BARREL_FILES);
    commit_deletion(root.path(), &["src/lib/index.ts"]);
    assert_selected_since_head_parent(root.path(), BARREL_SELECTION);
}

#[test]
fn a_staged_deleted_barrel_passed_with_changed_selects_its_importers_and_their_tests() {
    let root = repository(BARREL_FILES);
    git(root.path(), &["rm", "--quiet", "src/lib/index.ts"]);
    assert_eq!(
        selected_with_changed(root.path(), "src/lib/index.ts"),
        set(BARREL_SELECTION)
    );
}

#[test]
fn an_edited_barrel_selects_its_importers_and_their_tests() {
    let root = repository(BARREL_FILES);
    write_file(
        root.path(),
        "src/lib/index.ts",
        "export { x } from \"./b.js\";\nexport * from \"./c.js\";\nexport const added = 1;\n",
    );
    let files = selected_with_changed(root.path(), "src/lib/index.ts");
    for expected in BARREL_SELECTION {
        assert!(files.contains(*expected), "selected: {files:?}");
    }
    assert!(!files.contains("test/other.test.ts"), "selected: {files:?}");
}

fn data_repository(root_file: (&str, &str)) -> TempDir {
    let mut files: Vec<(&str, &str)> = vec![root_file];
    files.extend_from_slice(DATA_FILES);
    files.push((
        "tests/test_data.py",
        "from pathlib import Path\n\n\ndef test_data():\n    assert \"kit\" in (Path(__file__).parent.parent / \"fixtures\" / \"data.json\").read_text()\n",
    ));
    files.push((
        "tests/test_plain.py",
        "def test_plain():\n    assert True\n",
    ));
    repository(&files)
}

fn assert_data_file_selection(root: &Path) {
    git(root, &["rm", "--quiet", "fixtures/data.json"]);
    let files = selected_with_changed(root, "fixtures/data.json");
    assert!(files.contains("test/data.test.ts"), "selected: {files:?}");
    assert!(files.contains("tests/test_data.py"), "selected: {files:?}");
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
    assert!(
        !files.contains("tests/test_plain.py"),
        "selected: {files:?}"
    );
    assert!(!files.contains("fixtures/data.json"), "selected: {files:?}");
    git(root, &["commit", "--quiet", "-m", "delete"]);
    let committed = selected_since_head_parent(root, "test", &[]);
    assert_eq!(committed, files);
}

#[test]
fn a_deleted_data_file_selects_the_test_that_reads_it_under_a_package_json_root() {
    let root = data_repository(("package.json", "{\"name\":\"app\",\"private\":true}\n"));
    assert_data_file_selection(root.path());
}

#[test]
fn a_deleted_data_file_selects_the_test_that_reads_it_under_a_pyproject_root() {
    let root = data_repository((
        "pyproject.toml",
        "[project]\nname = \"app\"\nversion = \"0.1\"\n",
    ));
    assert_data_file_selection(root.path());
}

#[test]
fn an_edited_data_file_selects_the_test_that_reads_it_under_a_package_json_root() {
    let root = data_repository(("package.json", "{\"name\":\"app\",\"private\":true}\n"));
    write_file(root.path(), "fixtures/data.json", "{ \"kit\": false }\n");
    let files = selected_with_changed(root.path(), "fixtures/data.json");
    assert!(files.contains("test/data.test.ts"), "selected: {files:?}");
    assert!(!files.contains("test/plain.test.ts"), "selected: {files:?}");
}

#[test]
fn a_changed_path_with_no_file_no_content_and_no_importer_fails_closed() {
    let root = repository(RELATIVE_FILES);
    let (envelope, status) = soll_affected_with_status(
        root.path(),
        &["--changed", "src/ghost.ts", "--task", "test"],
    );
    assert_eq!(
        status,
        Some(1),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
    assert_eq!(
        envelope["ok"],
        Value::Bool(false),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
    assert!(
        envelope["errors"]
            .to_string()
            .contains("CHANGED_FILE_NOT_IN_GRAPH"),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
}

#[test]
fn a_committed_deletion_passed_with_changed_and_no_importer_fails_closed() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/unused.ts"]);
    let (envelope, status) = soll_affected_with_status(
        root.path(),
        &["--changed", "src/unused.ts", "--task", "test"],
    );
    assert_eq!(
        status,
        Some(1),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
    assert_eq!(
        envelope["ok"],
        Value::Bool(false),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
}

#[test]
fn a_deletion_with_content_at_the_revision_and_no_importer_exits_zero() {
    let root = repository(RELATIVE_FILES);
    git(root.path(), &["rm", "--quiet", "src/unused.ts"]);
    let (envelope, status) = soll_affected_with_status(
        root.path(),
        &["--changed", "src/unused.ts", "--task", "test"],
    );
    assert_eq!(
        status,
        Some(0),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
    assert_eq!(
        envelope["ok"],
        Value::Bool(true),
        "errors: {}, ok: {}, status: {status:?}",
        envelope["errors"],
        envelope["ok"]
    );
}

#[test]
fn a_deleted_file_selects_its_importers_with_an_explicit_file_list() {
    let root = repository(RELATIVE_FILES);
    git(root.path(), &["rm", "--quiet", "src/b.ts"]);
    let listed: Vec<String> = ["soll.toml", "src/a.ts", "test/a.test.ts", "src/other.ts"]
        .iter()
        .map(|path| root.path().join(path).to_string_lossy().into_owned())
        .collect();
    let mut args = vec!["--files"];
    args.extend(listed.iter().map(String::as_str));
    args.extend(["--changed", "src/b.ts", "--task", "test"]);
    let files = files_of(&soll_affected(root.path(), &args));
    assert_eq!(files, set(&["src/a.ts", "test/a.test.ts"]));
}

const NEVER_IN_GRAPH: &[&str] = &[
    "README.md",
    "docs/guide.md",
    "docs/logo.png",
    "config/unused.yaml",
    "packages/lib/README.md",
];

const PULL_REQUEST_FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("README.md", "# fixture\n"),
    ("docs/guide.md", "# guide\n"),
    ("docs/logo.png", "\u{89}PNG\r\n\u{1a}\n"),
    ("config/unused.yaml", "key: value\n"),
    ("packages/lib/package.json", "{\"name\":\"@fx/lib\"}\n"),
    ("packages/lib/README.md", "# lib\n"),
    ("src/b.ts", "export const x = 1;\n"),
    (
        "src/a.ts",
        "import { x } from \"./b.js\";\nexport const y = x;\n",
    ),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
];

fn pull_request_branch() -> TempDir {
    let root = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in PULL_REQUEST_FILES {
        write_file(root.path(), path, content);
    }
    git(
        root.path(),
        &["init", "--quiet", "--initial-branch", "main"],
    );
    git(root.path(), &["add", "--all"]);
    git(root.path(), &["commit", "--quiet", "-m", "fixture"]);
    git(root.path(), &["checkout", "--quiet", "-b", "pr"]);
    root
}

fn assert_exit_zero_and_nothing_selected(root: &Path, args: &[&str], context: &str) {
    let (envelope, status) = soll_affected_with_status(root, args);
    let report = format!(
        "{context}: status {status:?}, ok {}, errors {}",
        envelope["ok"], envelope["errors"]
    );
    assert_eq!(status, Some(0), "{report}");
    assert_eq!(envelope["ok"], Value::Bool(true), "{report}");
    assert_eq!(files_of(&envelope), set(&[]), "{report}");
}

#[test]
fn a_committed_deletion_of_a_path_that_was_never_in_the_graph_exits_zero_with_changed_and_no_base()
{
    let root = pull_request_branch();
    commit_deletion(root.path(), NEVER_IN_GRAPH);
    for path in NEVER_IN_GRAPH {
        for task in ["test", "typecheck"] {
            for strict in [&[][..], &["--strict"][..]] {
                let mut args = vec!["--changed", path, "--task", task];
                args.extend_from_slice(strict);
                assert_exit_zero_and_nothing_selected(
                    root.path(),
                    &args,
                    &format!("{path} {args:?}"),
                );
            }
        }
    }
}

#[test]
fn a_pull_request_run_with_every_never_in_graph_path_and_an_edit_exits_zero() {
    let root = pull_request_branch();
    write_file(root.path(), "src/b.ts", "export const x = 2;\n");
    git(root.path(), &["add", "--all"]);
    for path in NEVER_IN_GRAPH {
        git(root.path(), &["rm", "--quiet", "--force", path]);
    }
    git(root.path(), &["commit", "--quiet", "-m", "pull request"]);
    let mut args = vec!["--task", "test", "--strict", "--changed", "src/b.ts"];
    args.extend(
        NEVER_IN_GRAPH
            .iter()
            .copied()
            .flat_map(|path| ["--changed", path]),
    );
    let (envelope, status) = soll_affected_with_status(root.path(), &args);
    assert_eq!(status, Some(0), "errors {}", envelope["errors"]);
    assert_eq!(
        files_of(&envelope),
        set(&["src/a.ts", "src/b.ts", "test/a.test.ts"])
    );
}

#[test]
fn a_committed_deletion_of_a_path_that_was_never_in_the_graph_exits_zero_with_bazel_labels() {
    let root = pull_request_branch();
    commit_deletion(root.path(), NEVER_IN_GRAPH);
    for path in NEVER_IN_GRAPH {
        let output = Command::new(env!("CARGO_BIN_EXE_soll"))
            .args([
                "affected",
                "--format",
                "bazel-labels",
                "--strict",
                "--changed",
                path,
            ])
            .current_dir(root.path())
            .output()
            .expect("soll runs");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{path}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn a_mistyped_path_on_a_pull_request_branch_still_fails_closed() {
    let root = pull_request_branch();
    commit_deletion(root.path(), NEVER_IN_GRAPH);
    let (envelope, status) = soll_affected_with_status(
        root.path(),
        &["--changed", "docs/gide.md", "--task", "test"],
    );
    assert_eq!(status, Some(1), "errors {}", envelope["errors"]);
    assert_eq!(envelope["ok"], Value::Bool(false));
}

#[test]
fn a_committed_deletion_with_an_importer_on_a_pull_request_branch_selects_the_importers() {
    let root = pull_request_branch();
    commit_deletion(root.path(), &["src/b.ts"]);
    let files = files_of(&soll_affected(
        root.path(),
        &["--changed", "src/b.ts", "--task", "test"],
    ));
    assert_eq!(files, set(&["src/a.ts", "test/a.test.ts"]));
}

#[test]
fn a_deletion_of_a_path_that_was_never_in_the_graph_exits_zero_with_a_base() {
    let root = pull_request_branch();
    commit_deletion(root.path(), NEVER_IN_GRAPH);
    assert_exit_zero_and_nothing_selected(
        root.path(),
        &["--base", "main", "--task", "test", "--strict"],
        "base only",
    );
    for path in NEVER_IN_GRAPH {
        assert_exit_zero_and_nothing_selected(
            root.path(),
            &[
                "--base",
                "main",
                "--changed",
                path,
                "--task",
                "test",
                "--strict",
            ],
            path,
        );
    }
}

fn clone_of(source: &Path) -> TempDir {
    let clone = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    git(
        clone.path(),
        &["clone", "--quiet", &source.to_string_lossy(), "."],
    );
    clone
}

fn detached_checkout_with_only_origin_main(
    keep_origin_head: bool,
    deleted: &[&str],
) -> (TempDir, TempDir) {
    let origin = pull_request_branch();
    git(origin.path(), &["checkout", "--quiet", "main"]);
    let checkout = clone_of(origin.path());
    git(checkout.path(), &["checkout", "--quiet", "-b", "pr"]);
    commit_deletion(checkout.path(), deleted);
    git(checkout.path(), &["checkout", "--quiet", "--detach"]);
    git(
        checkout.path(),
        &["branch", "--quiet", "--delete", "main", "pr"],
    );
    if !keep_origin_head {
        git(
            checkout.path(),
            &["remote", "set-head", "origin", "--delete"],
        );
    }
    (origin, checkout)
}

#[test]
fn a_deleted_readme_in_a_detached_checkout_with_only_origin_main_exits_zero() {
    for keep_origin_head in [true, false] {
        let (_origin, checkout) =
            detached_checkout_with_only_origin_main(keep_origin_head, &["README.md"]);
        assert_exit_zero_and_nothing_selected(
            checkout.path(),
            &["--changed", "README.md", "--task", "test", "--strict"],
            &format!("origin head kept: {keep_origin_head}"),
        );
    }
}

#[test]
fn a_deleted_readme_in_a_linked_worktree_exits_zero() {
    let main_checkout = pull_request_branch();
    git(main_checkout.path(), &["checkout", "--quiet", "main"]);
    let worktrees = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let worktree = worktrees.path().join("linked");
    git(
        main_checkout.path(),
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "feature",
            &worktree.to_string_lossy(),
        ],
    );
    commit_deletion(&worktree, &["README.md"]);
    assert_exit_zero_and_nothing_selected(
        &worktree,
        &["--changed", "README.md", "--task", "test", "--strict"],
        "linked worktree",
    );
}

#[test]
fn a_deleted_readme_and_a_deleted_file_with_importers_in_a_detached_checkout_select_the_importers()
{
    let (_origin, checkout) =
        detached_checkout_with_only_origin_main(true, &["README.md", "src/b.ts"]);
    let (envelope, status) = soll_affected_with_status(
        checkout.path(),
        &[
            "--changed",
            "README.md",
            "--changed",
            "src/b.ts",
            "--task",
            "test",
        ],
    );
    assert_eq!(status, Some(0), "errors {}", envelope["errors"]);
    assert_eq!(files_of(&envelope), set(&["src/a.ts", "test/a.test.ts"]));
}

#[test]
fn an_unresolved_path_next_to_a_deleted_file_keeps_the_selection_and_fails_closed() {
    let (_origin, checkout) =
        detached_checkout_with_only_origin_main(true, &["README.md", "src/b.ts"]);
    let (envelope, status) = soll_affected_with_status(
        checkout.path(),
        &[
            "--changed",
            "src/b.ts",
            "--changed",
            "src/ghost.ts",
            "--task",
            "test",
        ],
    );
    let report = format!("errors {}, ok {}", envelope["errors"], envelope["ok"]);
    assert_eq!(status, Some(1), "{report}");
    assert_eq!(envelope["ok"], Value::Bool(false), "{report}");
    assert_eq!(
        files_of(&envelope),
        set(&["src/a.ts", "test/a.test.ts"]),
        "{report}"
    );
    let errors = envelope["errors"].to_string();
    assert!(
        errors.contains("CHANGED_FILE_NOT_IN_GRAPH") && errors.contains("src/ghost.ts"),
        "{report}"
    );
    assert!(!errors.contains("src/b.ts"), "{report}");
}

fn rev_parse(root: &Path, revision: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", "--short=12", revision])
        .current_dir(root)
        .output()
        .expect("git runs");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn the_help_of_an_unresolved_path_names_the_base_that_the_run_got() {
    let root = repository(RELATIVE_FILES);
    commit_deletion(root.path(), &["src/unused.ts"]);
    let (envelope, status) = soll_affected_with_status(
        root.path(),
        &[
            "--changed",
            "src/ghost.ts",
            "--base",
            "HEAD~1",
            "--task",
            "test",
        ],
    );
    assert_eq!(status, Some(1), "errors {}", envelope["errors"]);
    let errors = envelope["errors"].to_string();
    assert!(errors.contains("HEAD~1"), "errors: {errors}");
    assert!(!errors.contains("pass --base"), "errors: {errors}");
}

#[test]
fn the_warning_for_a_deleted_file_names_the_merge_base_when_the_run_read_it() {
    let root = pull_request_branch();
    write_file(root.path(), "src/new.ts", "export const n = 1;\n");
    write_file(
        root.path(),
        "src/c.ts",
        "import { n } from \"./new.js\";\nexport const m = n;\n",
    );
    git(root.path(), &["add", "--all"]);
    git(root.path(), &["commit", "--quiet", "-m", "add"]);
    commit_deletion(root.path(), &["README.md", "src/new.ts"]);
    let envelope = soll_affected(
        root.path(),
        &[
            "--changed",
            "README.md",
            "--changed",
            "src/new.ts",
            "--task",
            "typecheck",
        ],
    );
    assert_eq!(files_of(&envelope), set(&["src/c.ts"]));
    let warnings = envelope["warnings"].to_string();
    let merge_base = rev_parse(root.path(), "main");
    assert!(
        warnings.contains("DELETED_FILE_NOT_IN_REVISION") && warnings.contains(&merge_base),
        "merge base {merge_base}, warnings: {warnings}"
    );
}

#[test]
fn two_deleted_files_read_their_content_at_different_revisions() {
    let root = pull_request_branch();
    write_file(root.path(), "src/new.ts", "export const n = 1;\n");
    write_file(
        root.path(),
        "src/c.ts",
        "import { n } from \"./new.js\";\nexport const m = n;\n",
    );
    git(root.path(), &["add", "--all"]);
    git(root.path(), &["commit", "--quiet", "-m", "add"]);
    commit_deletion(root.path(), &["src/b.ts"]);
    git(root.path(), &["rm", "--quiet", "src/new.ts"]);
    let envelope = soll_affected(
        root.path(),
        &[
            "--changed",
            "src/b.ts",
            "--changed",
            "src/new.ts",
            "--task",
            "typecheck",
        ],
    );
    assert_eq!(
        files_of(&envelope),
        set(&["src/a.ts", "src/c.ts", "test/a.test.ts"])
    );
    assert!(
        envelope["warnings"].is_null(),
        "warnings: {}",
        envelope["warnings"]
    );
}
