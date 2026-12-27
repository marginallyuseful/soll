use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    git(root, &["init", "--quiet"]);
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "one"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .arg("--no-cache")
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn affected(root: &Path, changed: &str, task: Option<&str>) -> Vec<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    let mut files: Vec<String> = soll(root, &args)["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort();
    files
}

const TASKS: [Option<&str>; 2] = [None, Some("test")];

const TEST_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";
const SOURCE: &str = "export const value = 1;\n";
const LITERAL_CONFIG: &str = "export default { test: { setupFiles: [\"./setup.ts\"] } };\n";
const REEXPORT: &str = "export { default } from \"@scope/vitest-config\";\n";
const IMPORTED_DEFAULT: &str =
    "import shared from \"@scope/vitest-config\";\nexport default shared;\n";

fn selected_for(files: &[(&str, &str)], changed: &str) -> Vec<(Option<&'static str>, Vec<String>)> {
    let repository = repository(files);
    TASKS
        .iter()
        .map(|task| (*task, affected(repository.path(), changed, *task)))
        .collect()
}

fn assert_selects(files: &[(&str, &str)], changed: &str, expected: &str) {
    let failures: Vec<String> = selected_for(files, changed)
        .into_iter()
        .filter(|(_, selected)| !selected.iter().any(|path| path == expected))
        .map(|(task, selected)| {
            format!("task {task:?}: {expected} missing for a change of {changed}: {selected:?}")
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn assert_skips(files: &[(&str, &str)], changed: &str, skipped: &str) {
    let failures: Vec<String> = selected_for(files, changed)
        .into_iter()
        .filter(|(_, selected)| selected.iter().any(|path| path.starts_with(skipped)))
        .map(|(task, selected)| {
            let count = selected
                .iter()
                .filter(|path| path.starts_with(skipped))
                .count();
            format!("task {task:?}: {count} files of {skipped} selected for a change of {changed}")
        })
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn two_packages(open_config: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![
        ("packages/a/package.json", "{\"name\":\"a\"}\n"),
        ("packages/b/package.json", "{\"name\":\"b\"}\n"),
        ("packages/a/vitest.config.ts", LITERAL_CONFIG),
        ("packages/a/setup.ts", SOURCE),
        ("packages/b/vitest.config.ts", open_config),
        ("tools/t.test.ts", TEST_FILE),
    ]
}

fn nested_configs(open_config: &'static str) -> Vec<(&'static str, &'static str)> {
    vec![
        ("apps/package.json", "{\"name\":\"apps\"}\n"),
        ("apps/web/package.json", "{\"name\":\"web\"}\n"),
        ("apps/vitest.config.ts", LITERAL_CONFIG),
        ("apps/setup.ts", SOURCE),
        ("apps/web/vitest.config.ts", open_config),
        ("apps/web/x.test.ts", TEST_FILE),
    ]
}

#[test]
fn reexport_config_beside_a_literal_config_keeps_the_test_outside_both() {
    for open_config in [REEXPORT, IMPORTED_DEFAULT] {
        let files = two_packages(open_config);
        assert_selects(&files, "packages/a/setup.ts", "tools/t.test.ts");
        assert_selects(&files, "packages/a/vitest.config.ts", "tools/t.test.ts");
    }
}

#[test]
fn reexport_config_below_a_literal_config_keeps_the_test_of_the_parent() {
    for open_config in [REEXPORT, IMPORTED_DEFAULT] {
        let files = nested_configs(open_config);
        assert_selects(&files, "apps/setup.ts", "apps/web/x.test.ts");
    }
}

#[test]
fn reexport_config_adds_its_own_edge_below_its_folder() {
    let files = two_packages(REEXPORT);
    let mut files = files;
    files.push(("packages/b/src/y.test.ts", TEST_FILE));
    assert_selects(
        &files,
        "packages/b/vitest.config.ts",
        "packages/b/src/y.test.ts",
    );
}

#[test]
fn default_include_list_of_vitest_does_not_open_the_pattern() {
    let mut files: Vec<(String, String)> = vec![
        ("package.json".into(), "{\"name\":\"r\"}\n".into()),
        (
            "vitest.config.ts".into(),
            "import { configDefaults, defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { include: [...configDefaults.include] } });\n".into(),
        ),
        ("src/a.test.ts".into(), TEST_FILE.into()),
    ];
    for index in 0..50 {
        files.push((format!("src/s{index}.ts"), SOURCE.into()));
    }
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_selects(&borrowed, "vitest.config.ts", "src/a.test.ts");
    assert_skips(&borrowed, "vitest.config.ts", "src/s");
}

#[test]
fn open_pattern_stays_below_the_config_folder() {
    let files = [
        ("packages/a/package.json", "{\"name\":\"a\"}\n"),
        (
            "packages/a/vitest.config.ts",
            "const list = get();\nexport default { test: { include: list } };\n",
        ),
        ("packages/a/src/s.ts", SOURCE),
        ("other/m1.ts", SOURCE),
        ("other/m2.ts", SOURCE),
    ];
    assert_selects(&files, "packages/a/vitest.config.ts", "packages/a/src/s.ts");
    assert_skips(&files, "packages/a/vitest.config.ts", "other/");
}

#[test]
fn define_config_of_an_imported_value_reads_the_imported_include() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "vitest.config.ts",
            "import { defineConfig } from \"vitest/config\";\nimport shared from \"./shared\";\nexport default defineConfig(shared);\n",
        ),
        ("shared.ts", "export default { test: { include: [\"t/**/*.ts\"] } };\n"),
        ("t/x.ts", SOURCE),
        ("src/s.ts", SOURCE),
    ];
    assert_selects(&files, "vitest.config.ts", "t/x.ts");
    assert_skips(&files, "vitest.config.ts", "src/");
}

#[test]
fn wrapped_imported_value_reads_the_imported_include() {
    let forms = [
        "export default defineConfig(shared);",
        "const c = defineConfig(shared);\nexport default c;",
        "const c = shared;\nexport default c;",
        "export default () => shared;",
        "export default shared as any;",
    ];
    for form in forms {
        let config = format!(
            "import {{ defineConfig }} from \"vitest/config\";\nimport shared from \"./shared\";\n{form}\n"
        );
        let files = [
            ("package.json", "{\"name\":\"r\"}\n"),
            ("vitest.config.ts", config.as_str()),
            (
                "shared.ts",
                "export default { test: { include: [\"t/**/*.ts\"] } };\n",
            ),
            ("t/x.ts", SOURCE),
            ("src/s.ts", SOURCE),
        ];
        assert_selects(&files, "vitest.config.ts", "t/x.ts");
        assert_skips(&files, "vitest.config.ts", "src/");
    }
}

const LISTED_DEFAULTS: [&str; 4] = [
    "const c = { test: {} };\nexport { c as default };\n",
    "const c = defineConfig({ test: {} });\nexport { c as default };\n",
    "import shared from \"@scope/vitest-config\";\nconst c = shared;\nexport { c as default };\n",
    "import shared from \"@scope/vitest-config\";\nconst c = defineConfig(shared);\nexport { c as default };\n",
];
const IMPORTED_LISTED: &str =
    "import shared from \"@scope/vitest-config\";\nexport { shared as default };\n";

const IMPORTING_TEST: &str =
    "import { x } from \"@app/u\";\nimport { it } from \"vitest\";\nit(\"a\", () => { x; });\n";

#[test]
fn listed_default_beside_a_literal_config_keeps_the_test_outside_both() {
    for open_config in LISTED_DEFAULTS.into_iter().chain([IMPORTED_LISTED]) {
        let files = two_packages(open_config);
        assert_selects(&files, "packages/a/setup.ts", "tools/t.test.ts");
    }
}

#[test]
fn listed_default_below_a_literal_config_keeps_the_test_of_the_parent() {
    for open_config in LISTED_DEFAULTS.into_iter().chain([IMPORTED_LISTED]) {
        let files = nested_configs(open_config);
        assert_selects(&files, "apps/setup.ts", "apps/web/x.test.ts");
    }
}

#[test]
fn listed_default_with_an_alias_keeps_the_alias_edge_of_the_parent_vite_config() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "vite.config.ts",
            "export default { resolve: { alias: { \"@app\": \"src\" } } };\n",
        ),
        ("src/u.ts", SOURCE),
        (
            "p/vite.config.ts",
            "const c = { resolve: { alias: { \"@other\": \"lib\" } } };\nexport { c as default };\n",
        ),
        ("p/x.test.ts", IMPORTING_TEST),
    ];
    assert_selects(&files, "src/u.ts", "p/x.test.ts");
}

#[test]
fn listed_default_with_an_alias_keeps_the_alias_config_of_another_package() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "packages/a/vitest.config.ts",
            "export default { test: { alias: { \"@app\": \"packages/a/src\" } } };\n",
        ),
        ("packages/a/src/u.ts", SOURCE),
        (
            "packages/b/vitest.config.ts",
            "const c = { test: { alias: { \"@b\": \"x\" } } };\nexport { c as default };\n",
        ),
        ("tools/t.test.ts", IMPORTING_TEST),
    ];
    assert_selects(&files, "packages/a/src/u.ts", "tools/t.test.ts");
}

#[test]
fn listed_default_with_an_alias_keeps_the_tsconfig_path_edge() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@app/*\":[\"src/*\"]}}}\n",
        ),
        ("src/u.ts", SOURCE),
        ("mocks/u.ts", SOURCE),
        (
            "vitest.config.ts",
            "const c = { test: { alias: { \"@app\": \"mocks\" } } };\nexport { c as default };\n",
        ),
        ("test/a.test.ts", IMPORTING_TEST),
    ];
    assert_selects(&files, "src/u.ts", "test/a.test.ts");
}

#[test]
fn listed_default_with_a_closed_include_keeps_the_test_outside_both() {
    let files =
        two_packages("export { c as default };\nconst c = { test: { include: [\"none/**\"] } };\n");
    assert_selects(&files, "packages/a/vitest.config.ts", "tools/t.test.ts");
}

fn error_messages(root: &Path, changed: &str, task: Option<&str>) -> Vec<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    soll(root, &args)["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter_map(|entry| entry["message"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn unreadable_include_in_an_imported_layer_gives_the_diagnostic() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "vitest.config.ts",
            "import { mergeConfig } from \"vitest/config\";\nimport shared from \"./shared\";\nexport default mergeConfig(shared, {});\n",
        ),
        (
            "shared.ts",
            "const list = get();\nexport default { test: { include: list } };\n",
        ),
        ("src/s.ts", SOURCE),
    ];
    let repository = repository(&files);
    for task in TASKS {
        let messages = error_messages(repository.path(), "vitest.config.ts", task);
        assert!(
            messages.iter().any(|message| message
                == "vitest config key 'include' could not be statically analyzed: OpenPattern"),
            "task {task:?}: {messages:?}"
        );
    }
}

#[test]
fn unreadable_default_beside_an_alias_config_keeps_the_alias_edge() {
    for open_config in [REEXPORT, IMPORTED_DEFAULT, IMPORTED_LISTED] {
        let files = [
            ("package.json", "{\"name\":\"r\"}\n"),
            (
                "packages/a/vitest.config.ts",
                "export default { test: { alias: { \"@app\": \"packages/a/src\" } } };\n",
            ),
            ("packages/a/src/u.ts", SOURCE),
            ("packages/b/vitest.config.ts", open_config),
            ("tools/t.test.ts", IMPORTING_TEST),
        ];
        assert_selects(&files, "packages/a/src/u.ts", "tools/t.test.ts");
    }
}

fn open_config_beside_tests() -> Vec<(&'static str, &'static str)> {
    vec![
        ("package.json", "{\"name\":\"r\"}\n"),
        ("packages/b/vitest.config.ts", REEXPORT),
        ("packages/b/same.test.ts", TEST_FILE),
        ("packages/b/src/below.test.ts", TEST_FILE),
        ("packages/c/sibling.test.ts", TEST_FILE),
        ("packages/bb/near.test.ts", TEST_FILE),
    ]
}

#[test]
fn open_config_reaches_a_test_in_its_own_folder() {
    assert_selects(
        &open_config_beside_tests(),
        "packages/b/vitest.config.ts",
        "packages/b/same.test.ts",
    );
}

#[test]
fn open_config_reaches_a_test_in_a_folder_below() {
    assert_selects(
        &open_config_beside_tests(),
        "packages/b/vitest.config.ts",
        "packages/b/src/below.test.ts",
    );
}

#[test]
fn open_config_does_not_reach_a_test_in_a_sibling_folder() {
    let files = open_config_beside_tests();
    assert_skips(&files, "packages/b/vitest.config.ts", "packages/c/");
    assert_skips(&files, "packages/b/vitest.config.ts", "packages/bb/");
}

#[test]
fn open_config_in_a_parent_folder_reaches_the_tests_of_its_children() {
    let files = [
        ("package.json", "{\"name\":\"r\"}\n"),
        ("packages/vitest.config.ts", REEXPORT),
        ("packages/a/x.test.ts", TEST_FILE),
        ("packages/a/deep/y.test.ts", TEST_FILE),
        ("other/z.test.ts", TEST_FILE),
    ];
    assert_selects(&files, "packages/vitest.config.ts", "packages/a/x.test.ts");
    assert_selects(
        &files,
        "packages/vitest.config.ts",
        "packages/a/deep/y.test.ts",
    );
    assert_skips(&files, "packages/vitest.config.ts", "other/");
}
