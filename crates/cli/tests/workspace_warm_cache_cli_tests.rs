use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const MAIN_TS: &str = "apps/web/src/main.ts";
const MAIN_TEST_TS: &str = "apps/web/src/main.test.ts";
const BASE_FILES: [(&str, &str); 5] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        MAIN_TEST_TS,
        "import { main } from \"./main\";\nexport const check = main;\n",
    ),
    ("packages/kit/package.json", r#"{ "name": "@acme/kit" }"#),
    ("packages/kit/README.md", "Synthetic package.\n"),
];

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn write(repository: &Path, path: &str, content: &str) {
    let file = repository.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn commit(repository: &Path, message: &str) {
    git(repository, &["add", "--all"]);
    git(repository, &["commit", "--quiet", "-m", message]);
}

fn repository_importing(specifier: &str, extra_files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in BASE_FILES.iter().chain(extra_files) {
        write(repository.path(), path, content);
    }
    write(
        repository.path(),
        MAIN_TS,
        &format!("import {{ value }} from \"{specifier}\";\nexport const main = value;\n"),
    );
    git(repository.path(), &["init", "--quiet"]);
    commit(repository.path(), "synthetic fixture");
    repository
}

struct SollRun {
    envelope: Value,
}

impl SollRun {
    fn errors(&self) -> Vec<&str> {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| error["message"].as_str())
            .collect()
    }

    fn files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = self.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect();
        files.sort_unstable();
        files
    }

    fn edge(&self, specifier: &str) -> (&str, &str) {
        let edges: Vec<&Value> = self.envelope["data"]["edges"]
            .as_array()
            .expect("the data has edges")
            .iter()
            .filter(|edge| edge["rawSpecifier"] == specifier)
            .collect();
        assert_eq!(edges.len(), 1, "one edge for {specifier}: {edges:?}");
        (
            edges[0]["to"].as_str().expect("the edge has a target"),
            edges[0]["kind"].as_str().expect("the edge has a kind"),
        )
    }
}

fn soll(repository: &Path, args: &[&str]) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    SollRun {
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn sorted(mut files: [&str; 3]) -> [&str; 3] {
    files.sort_unstable();
    files
}

fn assert_an_added_file_resolves_after_a_warm_run(
    specifier: &str,
    extra_files: &[(&str, &str)],
    added: &str,
) {
    let repository = repository_importing(specifier, extra_files);

    let warm = soll(repository.path(), &["inspect", MAIN_TS]);
    assert_eq!(warm.edge(specifier), (specifier, "Unresolved"));
    assert_eq!(warm.errors().len(), 1, "{:?}", warm.errors());

    write(repository.path(), added, "export const value = 1;\n");
    commit(repository.path(), "add the imported file");
    let inspected = soll(repository.path(), &["inspect", MAIN_TS]);
    let affected = soll(repository.path(), &["affected", "--changed", added]);

    assert_eq!(inspected.edge(specifier), (added, "Resolved"));
    assert_eq!(inspected.errors(), Vec::<&str>::new());
    assert_eq!(affected.files(), sorted([MAIN_TEST_TS, MAIN_TS, added]));
}

fn assert_a_moved_file_resolves_to_its_new_path_after_a_warm_run(
    specifier: &str,
    before: &str,
    after: &str,
) {
    let repository = repository_importing(specifier, &[(before, "export const value = 1;\n")]);

    let warm = soll(repository.path(), &["inspect", MAIN_TS]);
    assert_eq!(warm.edge(specifier), (before, "Resolved"));

    let target = repository.path().join(after);
    std::fs::create_dir_all(target.parent().expect("a parent directory")).expect("directories");
    std::fs::rename(repository.path().join(before), target).expect("the file moves");
    commit(repository.path(), "move the imported file");
    let inspected = soll(repository.path(), &["inspect", MAIN_TS]);
    let affected = soll(repository.path(), &["affected", "--changed", after]);

    assert_eq!(inspected.edge(specifier), (after, "Resolved"));
    assert_eq!(inspected.errors(), Vec::<&str>::new());
    assert_eq!(affected.files(), sorted([MAIN_TEST_TS, MAIN_TS, after]));
}

fn assert_an_added_file_with_a_higher_priority_replaces_the_target_after_a_warm_run(
    specifier: &str,
    cached: &str,
    added: &str,
) {
    let repository = repository_importing(specifier, &[(cached, "export const value = 1;\n")]);

    let warm = soll(repository.path(), &["inspect", MAIN_TS]);
    assert_eq!(warm.edge(specifier), (cached, "Resolved"));

    write(repository.path(), added, "export const value = 2;\n");
    commit(repository.path(), "add a file with a higher priority");
    let inspected = soll(repository.path(), &["inspect", MAIN_TS]);
    let affected = soll(repository.path(), &["affected", "--changed", added]);

    assert_eq!(inspected.edge(specifier), (added, "Resolved"));
    assert_eq!(inspected.errors(), Vec::<&str>::new());
    assert_eq!(affected.files(), sorted([MAIN_TEST_TS, MAIN_TS, added]));
}

#[test]
fn workspace_warm_cache_cli_an_added_subpath_file_resolves_after_a_warm_run() {
    assert_an_added_file_resolves_after_a_warm_run(
        "@acme/kit/feature",
        &[],
        "packages/kit/feature.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_an_added_exports_target_resolves_after_a_warm_run() {
    assert_an_added_file_resolves_after_a_warm_run(
        "@acme/mapped/feature",
        &[(
            "packages/mapped/package.json",
            r#"{ "name": "@acme/mapped", "exports": { "./*": "./src/*.ts" } }"#,
        )],
        "packages/mapped/src/feature.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_an_added_package_entry_resolves_after_a_warm_run() {
    assert_an_added_file_resolves_after_a_warm_run("@acme/kit", &[], "packages/kit/src/index.ts");
}

#[test]
fn workspace_warm_cache_cli_an_added_relative_target_in_another_directory_resolves_after_a_warm_run(
) {
    assert_an_added_file_resolves_after_a_warm_run("../lib/util", &[], "apps/web/lib/util.ts");
}

#[test]
fn workspace_warm_cache_cli_a_moved_subpath_file_resolves_to_its_new_path_after_a_warm_run() {
    assert_a_moved_file_resolves_to_its_new_path_after_a_warm_run(
        "@acme/kit/feature",
        "packages/kit/feature.ts",
        "packages/kit/feature/index.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_a_moved_package_entry_resolves_to_its_new_path_after_a_warm_run() {
    assert_a_moved_file_resolves_to_its_new_path_after_a_warm_run(
        "@acme/kit",
        "packages/kit/src/index.ts",
        "packages/kit/lib/index.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_a_moved_relative_target_in_another_directory_resolves_to_its_new_path()
{
    assert_a_moved_file_resolves_to_its_new_path_after_a_warm_run(
        "../lib/util",
        "apps/web/lib/util.ts",
        "apps/web/lib/util/index.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_an_added_file_replaces_an_index_target_in_another_directory() {
    assert_an_added_file_with_a_higher_priority_replaces_the_target_after_a_warm_run(
        "../lib/util",
        "apps/web/lib/util/index.ts",
        "apps/web/lib/util.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_an_added_file_replaces_an_index_target_in_a_subdirectory() {
    assert_an_added_file_with_a_higher_priority_replaces_the_target_after_a_warm_run(
        "./sub/x",
        "apps/web/src/sub/x/index.ts",
        "apps/web/src/sub/x.ts",
    );
}

#[test]
fn workspace_warm_cache_cli_an_added_index_file_replaces_an_index_target_of_lower_priority() {
    assert_an_added_file_with_a_higher_priority_replaces_the_target_after_a_warm_run(
        "./sub/x",
        "apps/web/src/sub/x/index.tsx",
        "apps/web/src/sub/x/index.ts",
    );
}
