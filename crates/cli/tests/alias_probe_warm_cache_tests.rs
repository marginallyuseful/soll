use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

struct Case<'a> {
    files: &'a [(&'a str, &'a str)],
    entry: &'a str,
    specifier: &'a str,
    flags: &'a [&'a str],
    cached_target: &'a str,
    added_file: &'a str,
}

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

fn soll(repository: &Path, args: &[&str], flags: &[&str], no_cache: bool) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(args).args(flags).current_dir(repository);
    if no_cache {
        command.arg("--no-cache");
    }
    let output = command.output().expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn edge(envelope: &Value, specifier: &str) -> (String, String) {
    let edges: Vec<&Value> = envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["rawSpecifier"] == specifier)
        .collect();
    assert_eq!(edges.len(), 1, "one edge for {specifier}: {edges:?}");
    (
        edges[0]["to"].as_str().expect("a target").to_owned(),
        edges[0]["kind"].as_str().expect("a kind").to_owned(),
    )
}

fn affected_files(envelope: &Value) -> Vec<String> {
    let mut files: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort_unstable();
    files
}

fn assert_warm_equals_fresh_after_a_higher_priority_file(case: &Case) {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    git(root, &["init", "--quiet"]);
    for (path, content) in case.files {
        write(root, path, content);
    }
    commit(root, "one");

    let first = soll(root, &["inspect", case.entry], case.flags, false);
    assert_eq!(
        edge(&first, case.specifier),
        (case.cached_target.to_owned(), "Resolved".to_owned())
    );

    write(root, case.added_file, "export const value = 2;\n");
    commit(root, "two");

    let expected = (case.added_file.to_owned(), "Resolved".to_owned());
    let fresh = soll(root, &["inspect", case.entry], case.flags, true);
    assert_eq!(edge(&fresh, case.specifier), expected, "--no-cache");
    let warm = soll(root, &["inspect", case.entry], case.flags, false);
    assert_eq!(edge(&warm, case.specifier), expected, "warm cache");

    let fresh_affected = soll(
        root,
        &["affected", "--changed", case.added_file],
        case.flags,
        true,
    );
    let warm_affected = soll(
        root,
        &["affected", "--changed", case.added_file],
        case.flags,
        false,
    );
    assert!(
        affected_files(&fresh_affected).contains(&case.entry.to_owned()),
        "--no-cache selects the importer: {:?}",
        affected_files(&fresh_affected)
    );
    assert_eq!(
        affected_files(&warm_affected),
        affected_files(&fresh_affected)
    );
}

#[test]
fn alias_probe_warm_cache_tsconfig_paths_target_replaced_by_a_file_next_to_the_index_directory() {
    assert_warm_equals_fresh_after_a_higher_priority_file(&Case {
        files: &[
            (
                "tsconfig.json",
                r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["src/*"] } } }"#,
            ),
            ("src/lib/util/index.ts", "export const value = 1;\n"),
            (
                "src/main.ts",
                "import { value } from \"@/lib/util\";\nexport const main = value;\n",
            ),
        ],
        entry: "src/main.ts",
        specifier: "@/lib/util",
        flags: &["--provision", "tsconfig-paths"],
        cached_target: "src/lib/util/index.ts",
        added_file: "src/lib/util.ts",
    });
}

#[test]
fn alias_probe_warm_cache_package_imports_target_replaced_by_a_file_next_to_the_index_directory() {
    assert_warm_equals_fresh_after_a_higher_priority_file(&Case {
        files: &[
            (
                "package.json",
                r##"{ "name": "app", "imports": { "#util": "./lib/util" } }"##,
            ),
            ("lib/util/index.ts", "export const value = 1;\n"),
            (
                "src/main.ts",
                "import { value } from \"#util\";\nexport const main = value;\n",
            ),
        ],
        entry: "src/main.ts",
        specifier: "#util",
        flags: &[],
        cached_target: "lib/util/index.ts",
        added_file: "lib/util.ts",
    });
}

#[test]
fn alias_probe_warm_cache_vitest_alias_target_replaced_by_a_file_next_to_the_index_directory() {
    assert_warm_equals_fresh_after_a_higher_priority_file(&Case {
        files: &[
            (
                "vitest.config.ts",
                "export default { resolve: { alias: { '@app': 'src' } } };\n",
            ),
            ("src/utils/index.ts", "export const value = 1;\n"),
            (
                "src/main.test.ts",
                "import { value } from \"@app/utils\";\nexport const check = value;\n",
            ),
        ],
        entry: "src/main.test.ts",
        specifier: "@app/utils",
        flags: &[],
        cached_target: "src/utils/index.ts",
        added_file: "src/utils.ts",
    });
}

#[test]
fn alias_probe_warm_cache_tsconfig_paths_target_replaced_by_a_file_of_an_earlier_pattern_target() {
    assert_warm_equals_fresh_after_a_higher_priority_file(&Case {
        files: &[
            (
                "tsconfig.json",
                r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@/*": ["src/*", "generated/*"] } } }"#,
            ),
            ("generated/x.ts", "export const value = 1;\n"),
            (
                "src/main.ts",
                "import { value } from \"@/x\";\nexport const main = value;\n",
            ),
        ],
        entry: "src/main.ts",
        specifier: "@/x",
        flags: &["--provision", "tsconfig-paths"],
        cached_target: "generated/x.ts",
        added_file: "src/x.ts",
    });
}

#[test]
fn alias_probe_warm_cache_relative_import_control_resolves_to_the_added_file() {
    assert_warm_equals_fresh_after_a_higher_priority_file(&Case {
        files: &[
            ("lib/util/index.ts", "export const value = 1;\n"),
            (
                "src/main.ts",
                "import { value } from \"../lib/util\";\nexport const main = value;\n",
            ),
        ],
        entry: "src/main.ts",
        specifier: "../lib/util",
        flags: &[],
        cached_target: "lib/util/index.ts",
        added_file: "lib/util.ts",
    });
}
