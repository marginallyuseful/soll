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

fn assert_selects(root: &Path, changed: &str, expected: &[&str]) {
    let mut missing = Vec::new();
    for task in TASKS {
        let selected = affected(root, changed, task);
        for path in expected {
            if !selected.iter().any(|file| file == path) {
                missing.push(format!("task {task:?}: {path} missing from {selected:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

fn assert_omits(root: &Path, changed: &str, omitted: &[&str]) {
    let mut present = Vec::new();
    for task in TASKS {
        let selected = affected(root, changed, task);
        for path in omitted {
            if selected.iter().any(|file| file == path) {
                present.push(format!("task {task:?}: {path} in {selected:?}"));
            }
        }
    }
    assert!(present.is_empty(), "{present:#?}");
}

const TEST_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";

fn form_repository(config: &str) -> TempDir {
    repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("src/x.test.ts", TEST_FILE),
        ("a/p.check.ts", TEST_FILE),
        ("b/q.check.ts", TEST_FILE),
        ("setup.ts", "export const setup = 1;\n"),
        ("vitest.config.ts", config),
    ])
}

#[test]
fn if_returns_keep_every_include() {
    let repository = form_repository(
        "export default defineConfig(({ mode }) => {\n  if (mode === \"a\") {\n    return { test: { include: [\"a/**/*.check.ts\"] } };\n  }\n  if (mode === \"b\") {\n    return { test: { include: [\"b/**/*.check.ts\"] } };\n  }\n  return {};\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["src/x.test.ts", "a/p.check.ts", "b/q.check.ts"],
    );
}

#[test]
fn else_if_returns_keep_every_include() {
    let repository = form_repository(
        "export default defineConfig(({ mode }) => {\n  if (mode === \"a\") {\n    return { test: { include: [\"a/**/*.check.ts\"] } };\n  } else if (mode === \"b\") {\n    return { test: { include: [\"b/**/*.check.ts\"] } };\n  } else {\n    return {};\n  }\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["src/x.test.ts", "a/p.check.ts", "b/q.check.ts"],
    );
}

#[test]
fn try_catch_returns_keep_every_include() {
    let repository = form_repository(
        "export default defineConfig(() => {\n  try {\n    return { test: { include: [\"a/**/*.check.ts\"] } };\n  } catch (error) {\n    return { test: { include: [\"b/**/*.check.ts\"] } };\n  }\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["a/p.check.ts", "b/q.check.ts"],
    );
}

#[test]
fn switch_returns_keep_every_include() {
    let repository = form_repository(
        "export default defineConfig(({ mode }) => {\n  switch (mode) {\n    case \"a\":\n      return { test: { include: [\"a/**/*.check.ts\"] } };\n    case \"b\":\n      return { test: { include: [\"b/**/*.check.ts\"] } };\n    default:\n      return {};\n  }\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["src/x.test.ts", "a/p.check.ts", "b/q.check.ts"],
    );
}

#[test]
fn for_loop_return_keeps_every_include() {
    let repository = form_repository(
        "export default defineConfig(({ modes }) => {\n  for (const mode of modes) {\n    if (mode === \"a\") {\n      return { test: { include: [\"a/**/*.check.ts\"] } };\n    }\n  }\n  return { test: { include: [\"b/**/*.check.ts\"] } };\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["a/p.check.ts", "b/q.check.ts"],
    );
}

#[test]
fn while_loop_return_keeps_every_include() {
    let repository = form_repository(
        "export default defineConfig(({ queue }) => {\n  while (queue.length) {\n    return { test: { include: [\"a/**/*.check.ts\"] } };\n  }\n  return {};\n});\n",
    );
    assert_selects(
        repository.path(),
        "vitest.config.ts",
        &["a/p.check.ts", "src/x.test.ts"],
    );
}

#[test]
fn merge_config_first_object_setup_file_selects_the_tests() {
    let repository = form_repository(
        "export default mergeConfig({ test: { setupFiles: [\"./setup.ts\"] } }, base);\n",
    );
    assert_selects(repository.path(), "setup.ts", &["src/x.test.ts"]);
}

#[test]
fn merge_config_nested_define_config_setup_file_selects_the_tests() {
    let repository = form_repository(
        "export default mergeConfig(viteConfig, defineConfig({ test: { setupFiles: [\"./setup.ts\"] } }));\n",
    );
    assert_selects(repository.path(), "setup.ts", &["src/x.test.ts"]);
}

#[test]
fn merge_config_global_setup_selects_the_tests() {
    let repository = form_repository(
        "export default mergeConfig(viteConfig, defineConfig({ test: { globalSetup: \"./setup.ts\" } }));\n",
    );
    assert_selects(repository.path(), "setup.ts", &["src/x.test.ts"]);
}

const TYPE_FILE: &str = "export const value: number = 1;\n";

fn typed_repository(config: &str) -> TempDir {
    repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("src/x.test.ts", TEST_FILE),
        ("tc/t.tc.ts", TYPE_FILE),
        ("bench/b.bn.ts", TYPE_FILE),
        ("setup.ts", "export const setup = 1;\n"),
        ("vitest.config.ts", config),
    ])
}

fn mode_config(body: &str) -> String {
    format!("export default defineConfig(({{ mode }}) => {{\n{body}\n}});\n")
}

#[test]
fn typecheck_exclude_of_a_loop_return_keeps_the_include_of_an_if_return() {
    let repository = typed_repository(&mode_config(
        "if (mode) {\n  return { test: { typecheck: { include: [\"tc/**/*.tc.ts\"] } } };\n}\nfor (const item of [1]) {\n  return { test: { typecheck: { exclude: [\"tc/**\"] } } };\n}\nreturn {};",
    ));
    assert_selects(repository.path(), "vitest.config.ts", &["tc/t.tc.ts"]);
}

#[test]
fn benchmark_exclude_of_a_loop_return_keeps_the_include_of_an_if_return() {
    let repository = typed_repository(&mode_config(
        "if (mode) {\n  return { test: { benchmark: { include: [\"bench/**/*.bn.ts\"] } } };\n}\nfor (const item of [1]) {\n  return { test: { benchmark: { exclude: [\"bench/**\"] } } };\n}\nreturn {};",
    ));
    assert_selects(repository.path(), "vitest.config.ts", &["bench/b.bn.ts"]);
}

#[test]
fn typecheck_exclude_of_one_if_return_keeps_the_include_of_another() {
    let repository = typed_repository(&mode_config(
        "if (mode) {\n  return { test: { typecheck: { include: [\"tc/**/*.tc.ts\"] } } };\n}\nif (!mode) {\n  return { test: { typecheck: { exclude: [\"tc/**\"] } } };\n}\nreturn {};",
    ));
    assert_selects(repository.path(), "vitest.config.ts", &["tc/t.tc.ts"]);
}

#[test]
fn benchmark_exclude_of_one_if_return_keeps_the_include_of_another() {
    let repository = typed_repository(&mode_config(
        "if (mode) {\n  return { test: { benchmark: { include: [\"bench/**/*.bn.ts\"] } } };\n}\nif (!mode) {\n  return { test: { benchmark: { exclude: [\"bench/**\"] } } };\n}\nreturn {};",
    ));
    assert_selects(repository.path(), "vitest.config.ts", &["bench/b.bn.ts"]);
}

#[test]
fn typecheck_exclude_of_a_loop_function_keeps_the_include_of_a_merge_layer() {
    let repository = typed_repository(
        "export default mergeConfig({ test: { typecheck: { include: [\"tc/**/*.tc.ts\"] } } }, defineConfig(() => {\n  for (const item of [1]) {\n    return { test: { typecheck: { exclude: [\"tc/**\"] } } };\n  }\n}));\n",
    );
    assert_selects(repository.path(), "vitest.config.ts", &["tc/t.tc.ts"]);
}

#[test]
fn benchmark_exclude_of_a_loop_function_keeps_the_include_of_a_merge_layer() {
    let repository = typed_repository(
        "export default mergeConfig({ test: { benchmark: { include: [\"bench/**/*.bn.ts\"] } } }, defineConfig(() => {\n  for (const item of [1]) {\n    return { test: { benchmark: { exclude: [\"bench/**\"] } } };\n  }\n}));\n",
    );
    assert_selects(repository.path(), "vitest.config.ts", &["bench/b.bn.ts"]);
}

#[test]
fn typecheck_exclude_in_every_return_still_removes_the_file() {
    let repository = typed_repository(&mode_config(
        "if (mode) {\n  return { test: { typecheck: { include: [\"tc/**/*.tc.ts\"], exclude: [\"tc/**\"] } } };\n}\nfor (const item of [1]) {\n  return { test: { typecheck: { exclude: [\"tc/**\"] } } };\n}\nreturn {};",
    ));
    assert_omits(repository.path(), "vitest.config.ts", &["tc/t.tc.ts"]);
}

#[test]
fn typecheck_exclude_of_a_merge_layer_still_removes_the_file() {
    let repository = typed_repository(
        "export default mergeConfig({ test: { typecheck: { include: [\"tc/**/*.tc.ts\"] } } }, { test: { typecheck: { exclude: [\"tc/**\"] } } });\n",
    );
    assert_omits(repository.path(), "vitest.config.ts", &["tc/t.tc.ts"]);
}

#[test]
fn setup_file_in_a_loop_that_never_runs_selects_the_tests() {
    let repository = typed_repository(&mode_config(
        "for (const item of []) {\n  return { test: { setupFiles: [\"./setup.ts\"] } };\n}\nreturn {};",
    ));
    assert_selects(repository.path(), "setup.ts", &["src/x.test.ts"]);
}

#[test]
fn setup_file_of_a_loop_variable_selects_nothing() {
    let repository = typed_repository(&mode_config(
        "for (const file of [\"./setup.ts\"]) {\n  return { test: { setupFiles: [file] } };\n}\nreturn {};",
    ));
    assert_omits(repository.path(), "setup.ts", &["src/x.test.ts"]);
}

#[test]
fn setup_file_in_a_loop_keeps_the_test_that_imports_it() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "src/x.test.ts",
            "import { setup } from \"../setup\";\nimport { it } from \"vitest\";\nit(\"a\", () => setup);\n",
        ),
        ("setup.ts", "export const setup = 1;\n"),
        (
            "vitest.config.ts",
            &mode_config(
                "for (const item of [1]) {\n  return { test: { setupFiles: [\"./setup.ts\"] } };\n}\nreturn {};",
            ),
        ),
    ]);
    assert_selects(repository.path(), "setup.ts", &["src/x.test.ts"]);
}
