use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const TASKS: [&str; 2] = ["test", "typecheck"];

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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

struct Run {
    status: i32,
    envelope: serde_json::Value,
}

fn run(root: &Path, changed: &str, task: &str) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--task",
            task,
            "--changed",
            changed,
        ])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    Run {
        status: output.status.code().unwrap_or(-1),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn selected(root: &Path, changed: &str, task: &str) -> BTreeSet<String> {
    run(root, changed, task).envelope["data"]["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file["path"].as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn errors(root: &Path, changed: &str, task: &str) -> Vec<serde_json::Value> {
    run(root, changed, task).envelope["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn failing_tasks(files: &[(&str, &str)], changed: &str, test: &str, wanted: bool) -> Vec<String> {
    let repository = repository(files);
    TASKS
        .iter()
        .filter_map(|task| {
            let found = selected(repository.path(), changed, task);
            (found.contains(test) != wanted).then(|| format!("task {task}, selected: {found:?}"))
        })
        .collect()
}

fn assert_selects(files: &[(&str, &str)], changed: &str, test: &str) {
    let failed = failing_tasks(files, changed, test, true);
    assert!(failed.is_empty(), "{test} is not selected: {failed:?}");
}

fn assert_skips(files: &[(&str, &str)], changed: &str, test: &str) {
    let failed = failing_tasks(files, changed, test, false);
    assert!(failed.is_empty(), "{test} is selected: {failed:?}");
}

const NODE: &str = "import { execSync, spawnSync } from \"node:child_process\";\nimport fs from \"node:fs\";\nimport path from \"node:path\";\nimport { expect, it } from \"vitest\";\n";

fn spec(body: &str) -> String {
    format!("{NODE}it(\"case\", () => {{\n{body}\n}});\n")
}

#[test]
fn type_checker_test_follows_a_type_import_below_its_input_in_each_task() {
    let test =
        spec("execSync(\"tsc -p tsconfig.json\", { cwd: path.join(__dirname, \"../fixtures\") });");
    assert_selects(
        &[
            ("pkg/package.json", r#"{"name":"pkg"}"#),
            ("pkg/test/types.test.ts", &test),
            ("pkg/fixtures/tsconfig.json", "{}"),
            (
                "pkg/fixtures/program.ts",
                "import type { Shape } from \"../src/shape\";\nexport const s: Shape = 1;\n",
            ),
            ("pkg/src/shape.ts", "export type Shape = number;\n"),
        ],
        "pkg/src/shape.ts",
        "pkg/test/types.test.ts",
    );
}

#[test]
fn type_checker_test_follows_a_chain_of_type_imports() {
    let test = spec("spawnSync(\"tsc\", [\"-p\", \"../fixtures\"]);");
    assert_selects(
        &[
            ("pkg/package.json", r#"{"name":"pkg"}"#),
            ("pkg/test/types.test.ts", &test),
            (
                "pkg/fixtures/program.ts",
                "import type { A } from \"../src/a\";\nexport const s: A = 1;\n",
            ),
            (
                "pkg/src/a.ts",
                "import type { B } from \"./b\";\nexport type A = B;\n",
            ),
            ("pkg/src/b.ts", "export type B = number;\n"),
        ],
        "pkg/src/b.ts",
        "pkg/test/types.test.ts",
    );
}

#[test]
fn changed_path_that_is_absent_from_the_revision_keeps_the_error_of_main() {
    let test = spec("execSync(\"tsc --noEmit\");");
    let repository = repository(&[
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/src/lib.ts", "export const l = 1;\n"),
        ("pkg/test/a.test.ts", &test),
    ]);
    for task in TASKS {
        let result = run(repository.path(), "pkg/src/gone.ts", task);
        let codes: Vec<&str> = result.envelope["errors"]
            .as_array()
            .expect("errors")
            .iter()
            .filter_map(|error| error["code"].as_str())
            .collect();
        assert_eq!(result.status, 1, "task {task}: {}", result.envelope);
        assert_eq!(codes, ["CHANGED_FILE_NOT_IN_GRAPH"], "task {task}");
    }
}

fn comparison_files<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut files = vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        (".gitignore", "dist/\n"),
        ("pkg/src/index.ts", "export const x = 1;\n"),
    ];
    files.extend_from_slice(extra);
    files
}

const COMPARE_ONLY: &str = "import { expect, it } from \"vitest\";\nit(\"names\", () => {\n  expect(out(1)).toBe(\"dist/index.js\");\n  expect(out(2)).toEqual([\"./dist/b.js\"]);\n});\nconst out = (n: number) => (n === 1 ? \"dist/index.js\" : [\"./dist/b.js\"]);\n";

#[test]
fn string_compare_of_an_output_path_gives_no_diagnostic() {
    let other = COMPARE_ONLY.replace("names", "other");
    let repository = repository(&comparison_files(&[
        ("pkg/test/a.test.ts", COMPARE_ONLY),
        ("pkg/test/b.test.ts", &other),
    ]));
    for task in TASKS {
        let found = errors(repository.path(), "pkg/src/index.ts", task);
        assert!(found.is_empty(), "task {task}: {found:?}");
    }
}

fn read_of(path: &str) -> String {
    spec(&format!(
        "expect(fs.readFileSync(path.join(__dirname, \"{path}\"), \"utf8\")).toContain(\"x\");"
    ))
}

#[test]
fn read_of_an_undeclared_output_gives_a_diagnostic_with_a_working_remedy() {
    let read = read_of("../dist/x.js");
    let repository = repository(&comparison_files(&[("pkg/test/a.test.ts", &read)]));
    for task in TASKS {
        let found = errors(repository.path(), "pkg/src/index.ts", task);
        assert_eq!(found.len(), 1, "task {task}: {found:?}");
        let message = found[0]["message"].as_str().unwrap_or_default();
        assert!(!message.contains("read rule"), "{message}");
        assert!(message.contains("declare it in main, module"), "{message}");
    }
}

#[test]
fn declaring_the_read_output_in_the_manifest_clears_the_diagnostic_and_links_the_entry() {
    let read = read_of("../dist/x.js");
    let repository = repository(&[
        ("pkg/package.json", r#"{"name":"pkg","main":"dist/x.js"}"#),
        (".gitignore", "dist/\n"),
        ("pkg/src/index.ts", "export const x = 1;\n"),
        ("pkg/test/a.test.ts", &read),
    ]);
    for task in TASKS {
        let found = errors(repository.path(), "pkg/src/index.ts", task);
        assert!(found.is_empty(), "task {task}: {found:?}");
        let files = selected(repository.path(), "pkg/src/index.ts", task);
        assert!(
            files.contains("pkg/test/a.test.ts"),
            "task {task}: {files:?}"
        );
    }
}

const BUNDLE_MANIFEST: &str = r#"{"name":"pkg","unpkg":"dist/pkg.global.js"}"#;

fn bundle_case(test_path: &str, body: &str) {
    let test = spec(body);
    let repository = repository(&[
        ("pkg/package.json", BUNDLE_MANIFEST),
        (".gitignore", "dist/\n"),
        ("pkg/src/index.ts", "export const x = 1;\n"),
        (test_path, &test),
    ]);
    for task in TASKS {
        let files = selected(repository.path(), "pkg/src/index.ts", task);
        assert!(files.contains(test_path), "{body}, task {task}: {files:?}");
        let found = errors(repository.path(), "pkg/src/index.ts", task);
        assert!(found.is_empty(), "{body}, task {task}: {found:?}");
    }
}

#[test]
fn declared_bundle_links_from_the_package_root() {
    bundle_case(
        "pkg/test/e/a.test.ts",
        "fs.readFileSync(path.resolve(process.cwd(), \"./dist/pkg.global.js\"));",
    );
}

#[test]
fn declared_bundle_links_from_the_repository_root() {
    bundle_case(
        "pkg/test/a.test.ts",
        "fs.readFileSync(\"pkg/dist/pkg.global.js\");",
    );
}

#[test]
fn declared_bundle_links_a_join_on_a_root_constant() {
    bundle_case(
        "pkg/test/a.test.ts",
        "const root = path.resolve(__dirname, \"..\");\nfs.readFileSync(path.join(root, \"dist/pkg.global.js\"));",
    );
}

#[test]
fn declared_bundle_still_links_from_the_test_folder() {
    bundle_case(
        "pkg/test/a.test.ts",
        "fs.readFileSync(path.resolve(__dirname, \"../dist/pkg.global.js\"));",
    );
}

const PLAYWRIGHT: &str = "import { expect, test } from \"@playwright/test\";\n";

#[test]
fn helper_with_a_screenshot_matcher_gives_the_baselines_to_the_spec_that_imports_it() {
    let helper = "export async function shot(expect: any, page: any) {\n  await expect(page).toHaveScreenshot();\n}\n";
    let spec_source = format!("{PLAYWRIGHT}import {{ shot }} from \"./util\";\ntest(\"case\", async ({{ page }}) => shot(expect, page));\n");
    assert_selects(
        &[
            ("e2e/util.ts", helper),
            ("e2e/a.spec.ts", &spec_source),
            ("e2e/a.spec.ts-snapshots/frame-1.png", "x"),
        ],
        "e2e/a.spec.ts-snapshots/frame-1.png",
        "e2e/a.spec.ts",
    );
}

#[test]
fn helper_with_an_image_snapshot_gives_the_baselines_to_the_test_that_imports_it() {
    let helper = "export const m = (expect: any) => expect(1).toMatchImageSnapshot();\n";
    let source = "import { it, expect } from \"vitest\";\nimport { m } from \"./helpers/h\";\nit(\"zz\", () => m(expect));\n";
    assert_selects(
        &[
            ("p/package.json", r#"{"name":"p"}"#),
            ("p/test/helpers/h.ts", helper),
            ("p/test/a.test.ts", source),
            ("p/test/__image_snapshots__/a-test-ts-zz-1-snap.png", "x"),
        ],
        "p/test/__image_snapshots__/a-test-ts-zz-1-snap.png",
        "p/test/a.test.ts",
    );
}

#[test]
fn helper_without_a_matcher_gives_no_baseline_to_the_spec() {
    let helper = "export const shot = () => 1;\n";
    let spec_source = format!(
        "{PLAYWRIGHT}import {{ shot }} from \"./util\";\ntest(\"case\", async () => shot());\n"
    );
    assert_skips(
        &[
            ("e2e/util.ts", helper),
            ("e2e/a.spec.ts", &spec_source),
            ("e2e/a.spec.ts-snapshots/frame-1.png", "x"),
        ],
        "e2e/a.spec.ts-snapshots/frame-1.png",
        "e2e/a.spec.ts",
    );
}

const DYNAMIC_CONFIG: &str =
    "import path from \"node:path\";\nexport default { testDir: path.join(__dirname, \"e2e\") };\n";

#[test]
fn text_snapshot_of_a_vitest_test_does_not_link_to_the_images_of_a_playwright_config() {
    let source = "import { expect, test } from \"vitest\";\ntest(\"text\", () => expect(1).toMatchSnapshot());\n";
    assert_skips(
        &[
            ("playwright.config.ts", DYNAMIC_CONFIG),
            ("web/public/img/logo.png", "x"),
            ("packages/p1/test/t1.test.ts", source),
        ],
        "web/public/img/logo.png",
        "packages/p1/test/t1.test.ts",
    );
}

#[test]
fn text_snapshot_of_a_playwright_spec_keeps_the_images_of_its_config() {
    let source = format!(
        "{PLAYWRIGHT}test(\"image\", async () => expect(Buffer.from(\"\")).toMatchSnapshot());\n"
    );
    assert_selects(
        &[
            ("playwright.config.ts", DYNAMIC_CONFIG),
            ("web/public/img/logo.png", "x"),
            ("e2e/a.spec.ts", &source),
        ],
        "web/public/img/logo.png",
        "e2e/a.spec.ts",
    );
}

#[test]
fn regular_expression_exec_is_no_process_call() {
    let test = spec("const m = /x/.exec(\"run tsc now\");\nexpect(m).toBeTruthy();");
    assert_skips(
        &[
            ("pkg/package.json", r#"{"name":"pkg"}"#),
            ("pkg/test/a.test.ts", &test),
            ("pkg/src/shape.ts", "export type S = number;\n"),
        ],
        "pkg/src/shape.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn type_checker_test_without_a_folder_ignores_a_markdown_file() {
    let test = spec("execSync(\"tsc --noEmit\");");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        ("pkg/src/shape.ts", "export type S = number;\n"),
        ("pkg/docs/readme.md", "docs\n"),
    ];
    assert_skips(&files, "pkg/docs/readme.md", "pkg/test/a.test.ts");
    assert_selects(&files, "pkg/src/shape.ts", "pkg/test/a.test.ts");
}

#[test]
fn unrelated_literal_folder_keeps_the_package_fallback_of_the_type_checker() {
    let test = spec("execSync(\"tsc --noEmit -p ../tsconfig.json\");\nconst out = path.join(__dirname, \"../out\");");
    assert_selects(
        &[
            ("pkg/package.json", r#"{"name":"pkg"}"#),
            ("pkg/test/a.test.ts", &test),
            ("pkg/out/keep.txt", "k"),
            ("pkg/src/shape.ts", "export type S = number;\n"),
        ],
        "pkg/src/shape.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn project_folder_of_the_type_checker_limits_its_input() {
    let test = spec("spawnSync(\"tsc\", [\"-p\", \"../fixtures\"]);");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        ("pkg/fixtures/tsconfig.json", "{}"),
        ("pkg/fixtures/p.ts", "export const p = 1;\n"),
        ("pkg/src/other.ts", "export const o = 1;\n"),
    ];
    assert_selects(&files, "pkg/fixtures/p.ts", "pkg/test/a.test.ts");
    assert_skips(&files, "pkg/src/other.ts", "pkg/test/a.test.ts");
}

fn keep_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "keep/package.json",
            r#"{"name":"keep","private":true,"main":"dist/index.js"}"#,
        ),
        ("keep/.gitignore", "dist\n"),
        ("keep/src/index.ts", "export const value = 1;\n"),
        ("keep/src/other.ts", "export const other = 2;\n"),
        (
            "keep/test/a.test.ts",
            "import { value } from \"../dist/index.js\";\nimport { expect, it } from \"vitest\";\nit(\"imports the entry\", () => expect(value).toBe(1));\n",
        ),
        (
            "kept/package.json",
            r#"{"name":"kept","private":true,"unpkg":"dist/kept.global.js"}"#,
        ),
        ("kept/.gitignore", "dist/*\n!dist/kept.global.js\n"),
        ("kept/dist/kept.global.js", "var kept = 1;\n"),
        ("kept/src/index.ts", "export const entry = 1;\n"),
        (
            "kept/test/bundle.test.ts",
            "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"reads\", () => {\n  expect(readFileSync(join(__dirname, \"../dist/kept.global.js\"), \"utf8\")).toContain(\"x\");\n});\n",
        ),
    ]
}

#[test]
fn import_that_another_reducer_resolves_keeps_its_edge_in_each_task() {
    let files = keep_files();
    assert_selects(&files, "keep/src/index.ts", "keep/test/a.test.ts");
    assert_skips(&files, "keep/src/other.ts", "keep/test/a.test.ts");
}

#[test]
fn literal_path_that_exists_keeps_its_edge_and_adds_no_entry_edge_in_each_task() {
    let files = keep_files();
    assert_selects(
        &files,
        "kept/dist/kept.global.js",
        "kept/test/bundle.test.ts",
    );
    assert_skips(&files, "kept/src/index.ts", "kept/test/bundle.test.ts");
}

const SHOT_CONFIG: &str =
    "export default { testDir: \"e2e\", snapshotPathTemplate: process.env.S };\n";

fn fixture_spec(import: &str, call: &str) -> String {
    format!("import {{ test, expect }} from \"{import}\";\ntest(\"home\", async ({{ page }}) => {{\n  expect(await page.screenshot()).{call};\n}});\n")
}

fn assert_fixture_chain(fixtures: &[(&str, &str)], import: &str) {
    for call in ["toMatchSnapshot()", "toMatchSnapshot(\"home.png\")"] {
        let source = fixture_spec(import, call);
        let mut files = vec![
            ("playwright.config.ts", SHOT_CONFIG),
            ("e2e/a.spec.ts", source.as_str()),
            ("shots/home.png", "x"),
        ];
        files.extend_from_slice(fixtures);
        assert_selects(&files, "shots/home.png", "e2e/a.spec.ts");
    }
}

#[test]
fn spec_that_takes_expect_from_a_reexporting_fixtures_file_keeps_the_images() {
    assert_fixture_chain(
        &[("e2e/fixtures.ts", "export * from \"@playwright/test\";\n")],
        "./fixtures",
    );
    assert_fixture_chain(
        &[(
            "e2e/fixtures.ts",
            "export { test, expect } from \"@playwright/test\";\n",
        )],
        "./fixtures",
    );
}

#[test]
fn spec_that_takes_expect_through_two_fixtures_files_keeps_the_images() {
    assert_fixture_chain(
        &[
            ("e2e/fixtures.ts", "export * from \"./base\";\n"),
            (
                "e2e/base.ts",
                "import { test as base, expect } from \"@playwright/test\";\nexport const test = base.extend({});\nexport { expect };\n",
            ),
        ],
        "./fixtures",
    );
}

#[test]
fn spec_that_takes_expect_through_a_hash_import_keeps_the_images() {
    assert_fixture_chain(
        &[
            (
                "package.json",
                r##"{"name":"root","imports":{"#fixtures":"./e2e/fixtures.ts"}}"##,
            ),
            ("e2e/fixtures.ts", "export * from \"@playwright/test\";\n"),
        ],
        "#fixtures",
    );
}

#[test]
fn spec_that_takes_expect_from_a_workspace_package_keeps_the_images() {
    assert_fixture_chain(
        &[
            (
                "package.json",
                r#"{"name":"root","private":true,"workspaces":["packages/*"]}"#,
            ),
            (
                "packages/fx/package.json",
                r#"{"name":"@acme/fx","main":"src/index.ts"}"#,
            ),
            (
                "packages/fx/src/index.ts",
                "export * from \"@playwright/test\";\n",
            ),
        ],
        "@acme/fx",
    );
}

#[test]
fn vitest_text_snapshot_through_a_helper_without_playwright_keeps_no_image() {
    let source = "import { expect, test } from \"./helper\";\ntest(\"text\", () => expect(1).toMatchSnapshot());\n";
    assert_skips(
        &[
            ("playwright.config.ts", SHOT_CONFIG),
            ("shots/home.png", "x"),
            (
                "src/helper.ts",
                "export { expect, test } from \"vitest\";\n",
            ),
            ("src/a.spec.ts", source),
        ],
        "shots/home.png",
        "src/a.spec.ts",
    );
}

fn checker_files<'a>(test: &'a str, extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
    let mut files = vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test),
        ("pkg/fixtures/tsconfig.json", "{}"),
        ("pkg/fixtures/p.ts", "export const p = 1;\n"),
        ("pkg/src/only.ts", "export const only = 1;\n"),
    ];
    files.extend_from_slice(extra);
    files
}

#[test]
fn project_call_beside_a_call_without_project_reads_the_package() {
    let test = spec("execSync(\"tsc -p ../fixtures\");\nexecSync(\"tsc --noEmit\");");
    assert_selects(
        &checker_files(&test, &[]),
        "pkg/src/only.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn project_call_beside_a_call_with_a_variable_project_reads_the_package() {
    let test = spec("execSync(\"tsc -p ../fixtures\");\nconst d = process.argv[2];\nspawnSync(\"tsc\", [\"-p\", d]);");
    assert_selects(
        &checker_files(&test, &[]),
        "pkg/src/only.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn project_call_beside_a_call_with_the_root_project_reads_the_root_files() {
    let test = spec("execSync(\"tsc -p ../fixtures\");\nexecSync(\"tsc -p ../../tsconfig.json\");");
    assert_selects(
        &checker_files(&test, &[("tsconfig.json", "{}")]),
        "pkg/src/only.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn project_option_of_another_command_is_no_project_of_the_checker() {
    let test = spec("execSync(\"tsc --noEmit && vitest --project other\");");
    assert_selects(
        &checker_files(&test, &[("pkg/other/o.ts", "export const o = 1;\n")]),
        "pkg/src/only.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn project_include_outside_its_folder_is_followed() {
    let test = spec("execSync(\"tsc -p ../fixtures/tsconfig.json\");");
    let files = checker_files(
        &test,
        &[(
            "pkg/fixtures/tsconfig.json",
            r#"{"include":["*.ts","../src"]}"#,
        )],
    );
    let files: Vec<(&str, &str)> = files
        .into_iter()
        .filter(|(path, content)| *path != "pkg/fixtures/tsconfig.json" || *content != "{}")
        .collect();
    assert_selects(&files, "pkg/src/only.ts", "pkg/test/a.test.ts");
}

#[test]
fn project_that_extends_a_config_with_an_include_follows_it() {
    let test = spec("execSync(\"tsc -p ../fixtures/tsconfig.json\");");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        (
            "pkg/fixtures/tsconfig.json",
            r#"{"extends":"../tsconfig.base.json"}"#,
        ),
        ("pkg/tsconfig.base.json", r#"{"include":["src"]}"#),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/other/o.ts", "export const o = 1;\n"),
    ];
    assert_selects(&files, "pkg/src/only.ts", "pkg/test/a.test.ts");
    assert_skips(&files, "pkg/other/o.ts", "pkg/test/a.test.ts");
}

#[test]
fn project_with_a_reference_follows_the_referenced_project() {
    let test = spec("execSync(\"tsc -p ../fixtures/tsconfig.json\");");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        (
            "pkg/fixtures/tsconfig.json",
            r#"{"files":["p.ts"],"references":[{"path":"../src"}]}"#,
        ),
        ("pkg/fixtures/p.ts", "export const p = 1;\n"),
        ("pkg/src/tsconfig.json", "{}"),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/other/o.ts", "export const o = 1;\n"),
    ];
    assert_selects(&files, "pkg/src/only.ts", "pkg/test/a.test.ts");
    assert_skips(&files, "pkg/other/o.ts", "pkg/test/a.test.ts");
}

#[test]
fn project_with_a_package_extends_reads_the_package() {
    let test = spec("execSync(\"tsc -p ../fixtures/tsconfig.json\");");
    let files = checker_files(
        &test,
        &[(
            "pkg/fixtures/tsconfig.json",
            r#"{"extends":"@acme/config/tsconfig.json"}"#,
        )],
    );
    let files: Vec<(&str, &str)> = files
        .into_iter()
        .filter(|(path, content)| *path != "pkg/fixtures/tsconfig.json" || *content != "{}")
        .collect();
    assert_selects(&files, "pkg/src/only.ts", "pkg/test/a.test.ts");
}

#[test]
fn unreadable_project_file_reads_the_package() {
    let test = spec("execSync(\"tsc -p ../fixtures/missing.json\");");
    assert_selects(
        &checker_files(&test, &[]),
        "pkg/src/only.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn a_literal_cwd_is_the_base_of_a_dot_project() {
    let test = spec("execSync(\"tsc -p .\", { cwd: path.join(__dirname, \"../fixtures\") });");
    let files = checker_files(&test, &[]);
    assert_selects(&files, "pkg/fixtures/p.ts", "pkg/test/a.test.ts");
    assert_skips(&files, "pkg/src/only.ts", "pkg/test/a.test.ts");
}

#[test]
fn directory_reader_with_a_checker_keeps_the_result_of_main_for_an_absent_path() {
    let test =
        spec("fs.readdirSync(path.join(__dirname, \"../data\"));\nexecSync(\"tsc --noEmit\");");
    let names: Vec<String> = (0..17).map(|n| format!("pkg/data/f{n}.txt")).collect();
    let mut files: Vec<(&str, &str)> = vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
    ];
    files.extend(names.iter().map(|name| (name.as_str(), "d")));
    let repository = repository(&files);
    for task in TASKS {
        let result = run(repository.path(), "pkg/data/gone.ts", task);
        assert_eq!(result.status, 0, "task {task}: {}", result.envelope);
        let found = selected(repository.path(), "pkg/data/gone.ts", task);
        assert!(
            found.contains("pkg/test/a.test.ts"),
            "task {task}: {found:?}"
        );
    }
}

#[test]
fn root_package_with_a_checker_test_reads_the_files_of_the_package() {
    for (command, config_path, config) in [
        ("tsc --noEmit", "tsconfig.json", "{}"),
        ("tsc -p .", "tsconfig.json", "{}"),
        ("tsc -p tsconfig.json", "tsconfig.json", "{}"),
        (
            "tsc -p tsconfig.build.json",
            "tsconfig.build.json",
            r#"{"include":["src"]}"#,
        ),
    ] {
        let test = spec(&format!("execSync(\"{command}\");"));
        assert_selects(
            &[
                ("package.json", r#"{"name":"root"}"#),
                ("test/a.test.ts", &test),
                (config_path, config),
                ("src/only.ts", "export const only = 1;\n"),
            ],
            "src/only.ts",
            "test/a.test.ts",
        );
    }
}

fn assert_process_form(header: &str, call: &str) {
    let source = format!(
        "{header}\nimport {{ it }} from \"vitest\";\nit(\"case\", async () => {{\n{call}\n}});\n"
    );
    assert_selects(
        &[
            ("pkg/package.json", r#"{"name":"pkg"}"#),
            ("pkg/test/a.test.ts", &source),
            ("pkg/src/shape.ts", "export type S = number;\n"),
        ],
        "pkg/src/shape.ts",
        "pkg/test/a.test.ts",
    );
}

#[test]
fn renamed_process_imports_start_the_type_checker() {
    assert_process_form(
        "import { exec as run } from \"node:child_process\";",
        "run(\"tsc --noEmit\");",
    );
    assert_process_form(
        "import { execSync as sh } from \"node:child_process\";",
        "sh(\"tsc --noEmit\");",
    );
    assert_process_form(
        "const { exec: run } = require(\"child_process\");",
        "run(\"tsc --noEmit\");",
    );
}

#[test]
fn promisified_process_call_starts_the_type_checker() {
    assert_process_form(
        "import { exec } from \"node:child_process\";\nimport { promisify } from \"node:util\";",
        "await promisify(exec)(\"tsc --noEmit\");",
    );
    assert_process_form(
        "import { exec } from \"node:child_process\";\nimport { promisify } from \"node:util\";\nconst run = promisify(exec);",
        "await run(\"tsc --noEmit\");",
    );
}

#[test]
fn regular_expression_in_a_variable_is_no_process_call() {
    for declaration in ["const re = /x/;", "const re = new RegExp(\"x\");"] {
        let test = spec(&format!(
            "{declaration}\nconst m = re.exec(\"run tsc now\");\nexpect(m).toBeTruthy();"
        ));
        assert_skips(
            &[
                ("pkg/package.json", r#"{"name":"pkg"}"#),
                ("pkg/test/a.test.ts", &test),
                ("pkg/src/shape.ts", "export type S = number;\n"),
            ],
            "pkg/src/shape.ts",
            "pkg/test/a.test.ts",
        );
    }
}

#[test]
fn spec_that_imports_the_playwright_test_entry_keeps_the_images() {
    for call in ["toMatchSnapshot()", "toMatchSnapshot(\"home.png\")"] {
        let source = fixture_spec("playwright/test", call);
        assert_selects(
            &[
                ("playwright.config.ts", SHOT_CONFIG),
                ("e2e/a.spec.ts", &source),
                ("shots/home.png", "x"),
            ],
            "shots/home.png",
            "e2e/a.spec.ts",
        );
    }
}

#[test]
fn spec_under_a_literal_test_folder_keeps_the_images_with_an_outside_fixtures_package() {
    assert_fixture_chain(&[], "@acme/outside-kit");
}

#[test]
fn vitest_text_snapshot_beside_a_literal_playwright_test_folder_keeps_no_image() {
    let source = "import { expect, test } from \"vitest\";\ntest(\"text\", () => expect(1).toMatchSnapshot());\n";
    assert_skips(
        &[
            ("playwright.config.ts", SHOT_CONFIG),
            ("shots/home.png", "x"),
            ("src/a.test.ts", source),
        ],
        "shots/home.png",
        "src/a.test.ts",
    );
}

fn run_in(root: &Path, changed: &str, task: Option<&str>) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--no-cache"]);
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
        .args(["--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file["path"].as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

const RUNS: [Option<&str>; 2] = [Some("test"), None];

fn failed_runs(files: &[(&str, &str)], changed: &str, test: &str, wanted: bool) -> Vec<String> {
    let repository = repository(files);
    RUNS.iter()
        .filter_map(|task| {
            let found = run_in(repository.path(), changed, *task);
            (found.contains(test) != wanted).then(|| format!("task {task:?}, selected: {found:?}"))
        })
        .collect()
}

fn assert_runs(files: &[(&str, &str)], changed: &str, test: &str, wanted: bool) {
    let failed = failed_runs(files, changed, test, wanted);
    assert!(
        failed.is_empty(),
        "{test} wanted {wanted} for {changed}: {failed:?}"
    );
}

fn config_dir_files<'a>(test: &'a str, leaf: &'a str, base: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test),
        ("pkg/tsconfig.json", leaf),
        ("shared/base.json", base),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/other/o.ts", "export const o = 1;\n"),
        ("src/up.ts", "export const up = 1;\n"),
    ]
}

const BASE_ROOT: &str = r#"{"include":["${configDir}/src"]}"#;
const EXTENDS_BASE: &str = r#"{"extends":"../shared/base.json"}"#;

#[test]
fn config_dir_in_the_include_of_an_extended_config_names_the_folder_of_the_leaf() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(&test, EXTENDS_BASE, BASE_ROOT);
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn config_dir_with_a_parent_segment_in_the_leaf_names_the_folder_above_and_keeps_the_leaf_folder() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(&test, r#"{"include":["${configDir}/../src"]}"#, "{}");
    assert_runs(&files, "src/up.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_in_the_files_of_a_config_names_a_file_of_the_leaf_folder() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(&test, r#"{"files":["${configDir}/src/only.ts"]}"#, "{}");
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn config_dir_inside_an_entry_reads_the_package() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(&test, r#"{"include":["src/${configDir}"]}"#, "{}");
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_entry_keeps_the_edge_of_an_import_that_main_resolves() {
    let test = format!(
        "import {{ extra }} from \"../extra/extra\";\n{}",
        spec("execSync(\"tsc -p .\");")
    );
    let mut files = config_dir_files(&test, EXTENDS_BASE, BASE_ROOT);
    files.push(("pkg/extra/extra.ts", "export const extra = 1;\n"));
    assert_runs(&files, "pkg/extra/extra.ts", "pkg/test/a.test.ts", true);
    let repository = repository(&files);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", "pkg/test/a.test.ts"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let kept = envelope["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .any(|edge| edge["rawSpecifier"] == "../extra/extra" && edge["to"] == "pkg/extra/extra.ts");
    assert!(kept, "the import edge of main is missing: {envelope}");
}

#[test]
fn spread_options_hide_the_cwd_and_read_the_package() {
    let test = spec("const o = { cwd: \"a\" };\nexecSync(\"tsc -p tsconfig.json\", { ...o });");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        ("pkg/tsconfig.json", r#"{"include":["src"]}"#),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/a/tsconfig.json", "{}"),
        ("pkg/a/p.ts", "export const p = 1;\n"),
    ];
    assert_runs(&files, "pkg/a/p.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn literal_cwd_without_a_spread_keeps_the_narrow_input() {
    let test = spec("execSync(\"tsc -p tsconfig.json\", { cwd: \"a\" });");
    let files = [
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test.as_str()),
        ("pkg/tsconfig.json", r#"{"include":["src"]}"#),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/a/tsconfig.json", "{}"),
        ("pkg/a/p.ts", "export const p = 1;\n"),
    ];
    assert_runs(&files, "pkg/a/p.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", false);
}

fn build_files(test: &str) -> Vec<(&str, &str)> {
    vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test),
        (
            "pkg/tsconfig.json",
            r#"{"files":[],"references":[{"path":"../lib"}]}"#,
        ),
        ("pkg/other/o.ts", "export const o = 1;\n"),
        ("lib/tsconfig.json", r#"{"include":["src"]}"#),
        ("lib/src/l.ts", "export const l = 1;\n"),
        ("lib/other/x.ts", "export const x = 1;\n"),
    ]
}

#[test]
fn build_mode_follows_a_reference_outside_the_package_and_keeps_the_package() {
    let test = spec("execSync(\"tsc -b\");");
    let files = build_files(&test);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "lib/other/x.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn build_mode_with_a_project_argument_follows_the_references_of_that_project() {
    let test = spec("execSync(\"tsc --build --verbose tsconfig.json\");");
    let files = build_files(&test);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

fn shared_files<'a>(test: &'a str, leaf: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        (
            "package.json",
            r#"{"name":"root","private":true,"workspaces":["pkg","shared"]}"#,
        ),
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("shared/package.json", r#"{"name":"shared"}"#),
        ("pkg/test/a.test.ts", test),
        ("pkg/tsconfig.json", leaf),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/other/o.ts", "export const o = 1;\n"),
        ("shared/tsconfig.json", r#"{"include":["src"]}"#),
        ("shared/src/s.ts", "export const s = 1;\n"),
        ("shared/other/x.ts", "export const x = 1;\n"),
    ]
}

const PKG_SRC: &str = r#"{"include":["src"]}"#;

#[test]
fn spread_options_keep_the_project_outside_the_package_in_each_call_form() {
    let forms = [
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p ../../shared\", { ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p ../../shared/tsconfig.json\", { ...o });",
        "const o = { stdio: \"pipe\" };\nspawnSync(\"tsc\", [\"-p\", \"../../shared\"], { ...o });",
        "const o = { stdio: \"pipe\" };\nspawnSync(\"tsc\", [\"-p\", \"../../shared/tsconfig.json\"], { stdio: \"inherit\", ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc --project=../../shared --noEmit\", { ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p ../../shared --noEmit\", { ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p shared\", { cwd: \"../..\", ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p .\", { cwd: path.join(__dirname, \"../../shared\"), ...o });",
        "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p .\", { ...o, cwd: path.join(__dirname, \"../../shared\") });",
        "execSync(\"tsc -p ../../shared\", { ...(process.env.CI ? { stdio: \"pipe\" } : {}) });",
    ];
    for form in forms {
        println!("form: {form}");
        let test = spec(form);
        let files = shared_files(&test, PKG_SRC);
        assert_runs(&files, "shared/src/s.ts", "pkg/test/a.test.ts", true);
        assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
    }
}

#[test]
fn spread_options_keep_the_package_and_the_include_outside_it() {
    let test = spec("const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p .\", { ...o });");
    let files = shared_files(&test, r#"{"include":["src","../shared/src"]}"#);
    assert_runs(&files, "shared/src/s.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
    let mut files = shared_files(&test, r#"{"extends":"../shared/b.json"}"#);
    files.push(("shared/b.json", r#"{"include":["../shared/src"]}"#));
    assert_runs(&files, "shared/src/s.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn spread_options_keep_the_edge_of_an_import_that_main_resolves() {
    let test = format!(
        "import {{ s }} from \"../../shared/src/s\";\n{}",
        spec("const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p ../../shared\", { ...o });")
    );
    let files = shared_files(&test, PKG_SRC);
    assert_runs(&files, "shared/src/s.ts", "pkg/test/a.test.ts", true);
    let repository = repository(&files);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", "pkg/test/a.test.ts"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let kept = envelope["data"]["edges"]
        .as_array()
        .expect("edges")
        .iter()
        .any(|edge| {
            edge["rawSpecifier"] == "../../shared/src/s" && edge["to"] == "shared/src/s.ts"
        });
    assert!(kept, "the import edge of main is missing: {envelope}");
}

#[test]
fn config_dir_entry_with_a_variable_inside_keeps_each_other_entry_and_the_package() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(
        &test,
        EXTENDS_BASE,
        r#"{"include":["x/${configDir}","../src"]}"#,
    );
    assert_runs(&files, "src/up.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_without_a_slash_names_the_folder_of_the_leaf() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = config_dir_files(&test, EXTENDS_BASE, r#"{"include":["${configDir}src"]}"#);
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn config_dir_in_lower_case_is_a_literal_entry_of_the_base_folder() {
    let test = spec("execSync(\"tsc -p .\");");
    let mut files = config_dir_files(
        &test,
        EXTENDS_BASE,
        r#"{"include":["${configdir}/src","../src"]}"#,
    );
    files.push(("shared/${configdir}/src/k.ts", "export const k = 1;\n"));
    assert_runs(&files, "src/up.ts", "pkg/test/a.test.ts", true);
    assert_runs(
        &files,
        "shared/${configdir}/src/k.ts",
        "pkg/test/a.test.ts",
        true,
    );
}

#[test]
fn config_dir_entry_keeps_the_literal_folder_that_exists_on_disk() {
    let test = spec("execSync(\"tsc -p .\");");
    let mut files = config_dir_files(&test, EXTENDS_BASE, BASE_ROOT);
    files.push(("shared/${configDir}/src/k.ts", "export const k = 1;\n"));
    assert_runs(
        &files,
        "shared/${configDir}/src/k.ts",
        "pkg/test/a.test.ts",
        true,
    );
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", false);
}

fn lib_files<'a>(test: &'a str, pkg: &'a str, lib: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        (
            "package.json",
            r#"{"name":"root","private":true,"workspaces":["pkg","tsc"]}"#,
        ),
        ("tsc/package.json", r#"{"name":"@repo/tsconfig"}"#),
        ("tsc/base.json", r#"{"compilerOptions":{}}"#),
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test),
        ("pkg/tsconfig.json", pkg),
        ("pkg/o.ts", "export const o = 1;\n"),
        ("lib/tsconfig.json", lib),
        ("lib/src/l.ts", "export const l = 1;\n"),
        ("lib/other/x.ts", "export const x = 1;\n"),
        ("lib2/tsconfig.json", r#"{"include":["src"]}"#),
        ("lib2/src/m.ts", "export const m = 1;\n"),
    ]
}

const TWO_REFS: &str = r#"{"files":[],"references":[{"path":"../lib"},{"path":"../lib2"}]}"#;

#[test]
fn build_mode_reads_a_reference_that_extends_a_package_and_the_later_reference() {
    let test = spec("execSync(\"tsc -b\");");
    let lib = r#"{"extends":"@repo/tsconfig/base.json","include":["src"]}"#;
    let files = lib_files(&test, TWO_REFS, lib);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "lib2/src/m.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "lib/other/x.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn build_mode_reads_a_reference_that_extends_an_array() {
    let test = spec("execSync(\"tsc -b\");");
    let lib = r#"{"extends":["../tsc/base.json"],"include":["src"]}"#;
    let files = lib_files(&test, TWO_REFS, lib);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "lib2/src/m.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn build_mode_reads_a_named_project_that_extends_a_package() {
    let test = spec("execSync(\"tsc -b\");");
    let pkg =
        r#"{"extends":"@repo/tsconfig/base.json","files":[],"references":[{"path":"../lib2"}]}"#;
    let files = lib_files(&test, pkg, r#"{"include":["src"]}"#);
    assert_runs(&files, "lib2/src/m.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn build_mode_continues_after_a_missing_reference() {
    let test = spec("execSync(\"tsc -b\");");
    let pkg = r#"{"files":[],"references":[{"path":"../none"},{"path":"../lib"}]}"#;
    let files = lib_files(&test, pkg, r#"{"include":["src"]}"#);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/o.ts", "pkg/test/a.test.ts", true);
    let pkg =
        r#"{"files":[],"references":[{"path":"../lib"},{"path":"../none"},{"path":"../lib2"}]}"#;
    let files = lib_files(&test, pkg, r#"{"include":["src"]}"#);
    assert_runs(&files, "lib2/src/m.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn build_mode_continues_after_a_missing_project_argument() {
    let test = spec("execSync(\"tsc -b ../../nope/tsconfig.json ../../lib/tsconfig.json\");");
    let files = lib_files(&test, r#"{"files":[]}"#, r#"{"include":["src"]}"#);
    assert_runs(&files, "lib/src/l.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "lib/other/x.ts", "pkg/test/a.test.ts", false);
}

#[test]
fn project_run_that_extends_a_package_or_an_array_keeps_the_package_of_main() {
    let test = spec("execSync(\"tsc -p ../tsconfig.json\");");
    for lib in [
        r#"{"extends":"@repo/tsconfig/base.json","include":["src"]}"#,
        r#"{"extends":["../tsc/base.json"],"include":["src"]}"#,
    ] {
        let files = lib_files(&test, lib, lib);
        assert_runs(&files, "pkg/o.ts", "pkg/test/a.test.ts", true);
    }
}

const CHECK: &str = "execSync(\"tsc -p .\");";

fn union_files<'a>(test: &'a str, leaf: &'a str, base: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut files = config_dir_files(test, leaf, base);
    files.push(("shared/lib.ts", "export const lib = 1;\n"));
    files
}

#[test]
fn config_dir_base_keeps_a_file_that_the_checker_reads_through_a_reference_comment() {
    let test = spec(CHECK);
    let mut files = union_files(&test, EXTENDS_BASE, BASE_ROOT);
    files.push((
        "pkg/src/a.ts",
        "/// <reference path=\"../../shared/s.ts\" />\nexport const a = 1;\n",
    ));
    files.push(("shared/s.ts", "export const s = 1;\n"));
    assert_runs(&files, "shared/s.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_base_keeps_a_file_that_the_checker_reads_through_an_import_type() {
    let test = spec(CHECK);
    let mut files = union_files(&test, EXTENDS_BASE, BASE_ROOT);
    files.push((
        "pkg/src/b.ts",
        "export type B = import(\"../../shared/t\").S;\n",
    ));
    files.push(("shared/t.ts", "export type S = string;\n"));
    assert_runs(&files, "shared/t.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_base_keeps_a_types_entry_of_the_base_file() {
    let test = spec(CHECK);
    let base = r#"{"include":["${configDir}/src"],"compilerOptions":{"types":["../shared/g"]}}"#;
    let mut files = union_files(&test, EXTENDS_BASE, base);
    files.push(("shared/g/index.d.ts", "declare const g: number;\n"));
    assert_runs(&files, "shared/g/index.d.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn config_dir_base_keeps_a_type_root_of_the_base_file() {
    let test = spec(CHECK);
    let base = r#"{"include":["${configDir}/src"],"compilerOptions":{"typeRoots":["./types"]}}"#;
    let mut files = union_files(&test, EXTENDS_BASE, base);
    files.push(("shared/types/g/index.d.ts", "declare const g: number;\n"));
    assert_runs(
        &files,
        "shared/types/g/index.d.ts",
        "pkg/test/a.test.ts",
        true,
    );
}

type Form<'a> = (
    &'a str,
    &'a str,
    &'a str,
    Vec<(&'a str, &'a str)>,
    &'a str,
    &'a str,
);

#[test]
fn config_dir_entry_forms_keep_the_base_folder_of_main_and_add_the_project_folder() {
    let nested = r#"{"extends":"../shared/mid.json"}"#;
    let referenced = r#"{"files":[],"references":[{"path":"../ref"}]}"#;
    let forms: Vec<Form> = vec![
        (
            "base src",
            EXTENDS_BASE,
            BASE_ROOT,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "leaf src",
            r#"{"include":["${configDir}/src"]}"#,
            "{}",
            vec![],
            CHECK,
            "pkg/other/o.ts",
        ),
        (
            "leaf with a parent segment",
            r#"{"include":["${configDir}/../src"]}"#,
            "{}",
            vec![],
            CHECK,
            "pkg/other/o.ts",
        ),
        (
            "all files",
            EXTENDS_BASE,
            r#"{"include":["${configDir}/**/*"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "alone",
            EXTENDS_BASE,
            r#"{"include":["${configDir}"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "no slash",
            EXTENDS_BASE,
            r#"{"include":["${configDir}src"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "suffix before the slash",
            EXTENDS_BASE,
            r#"{"include":["${configDir}x/src"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "glob",
            EXTENDS_BASE,
            r#"{"include":["${configDir}/src/**/*.ts"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "mixed list",
            EXTENDS_BASE,
            r#"{"include":["${configDir}/src","../src"]}"#,
            vec![],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "two levels of extends",
            nested,
            r#"{"include":["${configDir}/src"]}"#,
            vec![("shared/mid.json", r#"{"extends":"./deep/base.json"}"#)],
            CHECK,
            "shared/deep/lib.ts",
        ),
        (
            "referenced project",
            referenced,
            "{}",
            vec![("ref/tsconfig.json", r#"{"include":["${configDir}/src"]}"#)],
            CHECK,
            "ref/other.ts",
        ),
        (
            "referenced project with a base",
            referenced,
            BASE_ROOT,
            vec![("ref/tsconfig.json", r#"{"extends":"../shared/base.json"}"#)],
            CHECK,
            "shared/lib.ts",
        ),
        (
            "spread options",
            EXTENDS_BASE,
            BASE_ROOT,
            vec![],
            "const o = { stdio: \"pipe\" };\nexecSync(\"tsc -p .\", { ...o });",
            "shared/lib.ts",
        ),
    ];
    let mut failures: Vec<String> = Vec::new();
    for (name, leaf, base, extra, call, changed) in forms {
        let test = spec(call);
        let mut files = union_files(&test, leaf, base);
        files.extend(extra);
        files.push(("shared/deep/lib.ts", "export const deep = 1;\n"));
        files.push(("shared/deep/base.json", base));
        files.push(("ref/other.ts", "export const other = 1;\n"));
        let mut failed = failed_runs(&files, changed, "pkg/test/a.test.ts", true);
        if !name.starts_with("referenced") && !name.starts_with("suffix") {
            failed.extend(failed_runs(
                &files,
                "pkg/src/only.ts",
                "pkg/test/a.test.ts",
                true,
            ));
        }
        if !failed.is_empty() {
            failures.push(format!("form {name}: {failed:?}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} forms lose a file:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn config_dir_base_keeps_the_import_edge_and_the_input_edges_of_main_beside_the_new_edge() {
    let test = format!(
        "import {{ lib }} from \"../../shared/lib\";\n{}",
        spec(CHECK)
    );
    let mut files = union_files(&test, EXTENDS_BASE, BASE_ROOT);
    files.push(("shared/other.ts", "export const other = 1;\n"));
    assert_runs(&files, "shared/lib.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "shared/other.ts", "pkg/test/a.test.ts", true);
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
    let repository = repository(&files);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", "pkg/test/a.test.ts"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let envelope: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let edges = envelope["data"]["edges"].as_array().expect("edges");
    let has = |to: &str| edges.iter().any(|edge| edge["to"] == to);
    assert!(
        edges
            .iter()
            .any(|edge| edge["rawSpecifier"] == "../../shared/lib" && edge["to"] == "shared/lib.ts"),
        "the import edge of main is missing: {envelope}"
    );
    assert!(
        has("shared/other.ts"),
        "the base folder edge of main is missing: {envelope}"
    );
    assert!(
        has("pkg/src/only.ts"),
        "the project folder edge is missing: {envelope}"
    );
}

fn cycle_files<'a>(
    test: &'a str,
    leaf: &'a str,
    first: &'a str,
    second: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    let mut files = vec![
        ("pkg/package.json", r#"{"name":"pkg"}"#),
        ("pkg/test/a.test.ts", test),
        ("pkg/tsconfig.json", leaf),
        ("cfg/a.json", first),
        ("pkg/src/only.ts", "export const only = 1;\n"),
        ("pkg/other/o.ts", "export const o = 1;\n"),
    ];
    if let Some(second) = second {
        files.push(("cfg/b.json", second));
    }
    files
}

const CYCLE_LEAF: &str = r#"{"extends":"../cfg/a.json","include":["src"]}"#;
const CYCLE_LEAF_DIR: &str = r#"{"extends":"../cfg/a.json","include":["${configDir}/src"]}"#;
const CYCLE_LEAF_BARE: &str = r#"{"extends":"../cfg/a.json"}"#;
const EXTENDS_B: &str = r#"{"extends":"./b.json"}"#;
const EXTENDS_A: &str = r#"{"extends":"./a.json"}"#;

#[test]
fn extends_cycle_of_two_reads_the_package_in_project_mode() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = cycle_files(&test, CYCLE_LEAF, EXTENDS_B, Some(EXTENDS_A));
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn extends_to_itself_reads_the_package_in_project_mode() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = cycle_files(&test, CYCLE_LEAF, EXTENDS_A, None);
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn extends_cycle_with_a_configdir_include_reads_the_package_in_project_mode() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = cycle_files(&test, CYCLE_LEAF_DIR, EXTENDS_B, Some(EXTENDS_A));
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn extends_cycle_with_the_include_in_the_base_reads_the_package_in_project_mode() {
    let test = spec("execSync(\"tsc -p .\");");
    let first = r#"{"extends":"./b.json","include":["../pkg/src"]}"#;
    let files = cycle_files(&test, CYCLE_LEAF_BARE, first, Some(EXTENDS_A));
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn extends_cycle_with_a_configdir_include_in_the_base_reads_the_package_in_project_mode() {
    let test = spec("execSync(\"tsc -p .\");");
    let first = r#"{"extends":"./b.json","include":["${configDir}/src"]}"#;
    let files = cycle_files(&test, CYCLE_LEAF_BARE, first, Some(EXTENDS_A));
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", true);
}

#[test]
fn extends_chain_without_a_cycle_keeps_the_narrow_input() {
    let test = spec("execSync(\"tsc -p .\");");
    let files = cycle_files(&test, CYCLE_LEAF, EXTENDS_B, Some("{}"));
    assert_runs(&files, "pkg/other/o.ts", "pkg/test/a.test.ts", false);
    assert_runs(&files, "pkg/src/only.ts", "pkg/test/a.test.ts", true);
}
