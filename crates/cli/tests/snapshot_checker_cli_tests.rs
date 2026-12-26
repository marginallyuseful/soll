use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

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

fn envelope(root: &Path, changed: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selected(root: &Path, changed: &str) -> BTreeSet<String> {
    envelope(root, changed)["data"]["files"]
        .as_array()
        .expect("the envelope has files")
        .iter()
        .filter_map(|file| file["path"].as_str())
        .map(str::to_string)
        .collect()
}

const PLAYWRIGHT_UNNAMED_SPEC: &str = "app/e2e/gallery.spec.ts";
const PLAYWRIGHT_UNNAMED_BASELINE: &str =
    "app/e2e/gallery.spec.ts-snapshots/renders-the-gallery-1-chromium-linux.png";
const PLAYWRIGHT_TEXT_SPEC: &str = "app/e2e/text.spec.ts";
const PLAYWRIGHT_TEXT_BASELINE: &str =
    "app/e2e/text.spec.ts-snapshots/keeps-the-text-1-chromium-linux.txt";
const VITEST_UNNAMED_SPEC: &str = "app/e2e/panel.test.ts";
const VITEST_UNNAMED_BASELINE: &str =
    "app/e2e/__screenshots__/panel.test.ts/draws-the-panel-1-chromium-linux.png";
const NAMED_SPEC: &str = "app/e2e/named.spec.ts";
const NAMED_BASELINE: &str = "app/e2e/named.spec.ts-snapshots/named-chromium-linux.png";
const NAMED_OTHER_BASELINE: &str = "app/e2e/named.spec.ts-snapshots/other-chromium-linux.png";

fn unnamed_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("app/package.json", r#"{"name":"app","private":true}"#),
        (
            PLAYWRIGHT_UNNAMED_SPEC,
            "import { expect, test } from \"@playwright/test\";\ntest(\"renders the gallery\", async ({ page }) => {\n  await expect(page).toHaveScreenshot();\n});\n",
        ),
        (PLAYWRIGHT_UNNAMED_BASELINE, "baseline"),
        (
            PLAYWRIGHT_TEXT_SPEC,
            "import { expect, test } from \"@playwright/test\";\ntest(\"keeps the text\", async () => {\n  expect(\"abc\").toMatchSnapshot();\n});\n",
        ),
        (PLAYWRIGHT_TEXT_BASELINE, "baseline"),
        (
            VITEST_UNNAMED_SPEC,
            "import { expect, test } from \"vitest\";\nimport { page } from \"@vitest/browser/context\";\ntest(\"draws the panel\", async () => {\n  await expect(page.getByRole(\"main\")).toMatchScreenshot();\n});\n",
        ),
        (VITEST_UNNAMED_BASELINE, "baseline"),
        (
            NAMED_SPEC,
            "import { expect, test } from \"@playwright/test\";\ntest(\"named\", async ({ page }) => {\n  await expect(page).toHaveScreenshot(\"named.png\");\n});\n",
        ),
        (NAMED_BASELINE, "baseline"),
        (NAMED_OTHER_BASELINE, "baseline"),
    ]
}

#[test]
fn unnamed_to_have_screenshot_selects_the_spec_that_owns_the_folder() {
    let repository = repository(&unnamed_files());
    let files = selected(repository.path(), PLAYWRIGHT_UNNAMED_BASELINE);
    assert!(
        files.contains(PLAYWRIGHT_UNNAMED_SPEC),
        "selected: {files:?}"
    );
}

#[test]
fn unnamed_to_match_snapshot_selects_the_spec_for_a_text_baseline() {
    let repository = repository(&unnamed_files());
    let files = selected(repository.path(), PLAYWRIGHT_TEXT_BASELINE);
    assert!(files.contains(PLAYWRIGHT_TEXT_SPEC), "selected: {files:?}");
}

#[test]
fn unnamed_to_match_screenshot_selects_the_vitest_test() {
    let repository = repository(&unnamed_files());
    let files = selected(repository.path(), VITEST_UNNAMED_BASELINE);
    assert!(files.contains(VITEST_UNNAMED_SPEC), "selected: {files:?}");
}

#[test]
fn unnamed_baseline_does_not_select_a_spec_of_another_folder() {
    let repository = repository(&unnamed_files());
    let files = selected(repository.path(), PLAYWRIGHT_UNNAMED_BASELINE);
    assert!(!files.contains(PLAYWRIGHT_TEXT_SPEC), "selected: {files:?}");
    assert!(!files.contains(VITEST_UNNAMED_SPEC), "selected: {files:?}");
}

#[test]
fn named_screenshot_keeps_the_name_rule() {
    let repository = repository(&unnamed_files());
    let own = selected(repository.path(), NAMED_BASELINE);
    assert!(own.contains(NAMED_SPEC), "selected: {own:?}");
    let other = selected(repository.path(), NAMED_OTHER_BASELINE);
    assert!(!other.contains(NAMED_SPEC), "selected: {other:?}");
}

const IMAGE_TEST: &str = "ui/test/shot.test.ts";
const IMAGE_DEFAULT_BASELINE: &str = "ui/test/__image_snapshots__/shot-test-ts-renders-1-snap.png";
const IMAGE_OTHER_TEST_BASELINE: &str =
    "ui/test/__image_snapshots__/other-test-ts-renders-1-snap.png";
const IMAGE_IDENTIFIER_TEST: &str = "ui/test/hero.test.ts";
const IMAGE_IDENTIFIER_BASELINE: &str = "ui/test/__image_snapshots__/hero-banner-snap.png";
const IMAGE_DIRECTORY_TEST: &str = "ui/test/folder.test.ts";
const IMAGE_DIRECTORY_BASELINE: &str = "ui/test/__shots__/anything-snap.png";

fn image_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("ui/package.json", r#"{"name":"ui","private":true}"#),
        (
            IMAGE_TEST,
            "import { expect, it } from \"vitest\";\nit(\"renders\", async () => {\n  expect(Buffer.from(\"x\")).toMatchImageSnapshot();\n});\n",
        ),
        (IMAGE_DEFAULT_BASELINE, "baseline"),
        (IMAGE_OTHER_TEST_BASELINE, "baseline"),
        (
            IMAGE_IDENTIFIER_TEST,
            "import { expect, it } from \"vitest\";\nit(\"hero\", async () => {\n  expect(Buffer.from(\"x\")).toMatchImageSnapshot({ customSnapshotIdentifier: \"hero-banner\" });\n});\n",
        ),
        (IMAGE_IDENTIFIER_BASELINE, "baseline"),
        (
            IMAGE_DIRECTORY_TEST,
            "import { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"folder\", async () => {\n  expect(Buffer.from(\"x\")).toMatchImageSnapshot({ customSnapshotsDir: join(__dirname, \"__shots__\") });\n});\n",
        ),
        (IMAGE_DIRECTORY_BASELINE, "baseline"),
    ]
}

#[test]
fn image_snapshot_default_name_selects_the_test_by_its_file_name() {
    let repository = repository(&image_files());
    let files = selected(repository.path(), IMAGE_DEFAULT_BASELINE);
    assert!(files.contains(IMAGE_TEST), "selected: {files:?}");
}

#[test]
fn image_snapshot_of_another_test_file_does_not_select_the_test() {
    let repository = repository(&image_files());
    let files = selected(repository.path(), IMAGE_OTHER_TEST_BASELINE);
    assert!(!files.contains(IMAGE_TEST), "selected: {files:?}");
}

#[test]
fn image_snapshot_identifier_selects_the_test() {
    let repository = repository(&image_files());
    let files = selected(repository.path(), IMAGE_IDENTIFIER_BASELINE);
    assert!(files.contains(IMAGE_IDENTIFIER_TEST), "selected: {files:?}");
}

#[test]
fn image_snapshot_directory_option_selects_the_test() {
    let repository = repository(&image_files());
    let files = selected(repository.path(), IMAGE_DIRECTORY_BASELINE);
    assert!(files.contains(IMAGE_DIRECTORY_TEST), "selected: {files:?}");
}

const BUNDLE_TEST: &str = "pkg/test/bundle.test.ts";
const BUNDLE_SOURCE: &str = "pkg/src/index.ts";
const BUNDLE_OTHER: &str = "pkg/src/other.ts";
const UNPROVEN_TEST: &str = "lone/test/bundle.test.ts";
const UNPROVEN_SOURCE: &str = "lone/src/main.ts";

fn bundle_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "pkg/package.json",
            r#"{"name":"pkg","private":true,"main":"index.js","unpkg":"dist/pkg.global.js"}"#,
        ),
        ("pkg/.gitignore", "dist\n"),
        (
            "pkg/rollup.config.js",
            "export default {\n  input: \"src/index.ts\",\n  output: { file: \"dist/pkg.global.js\", format: \"iife\" },\n};\n",
        ),
        (BUNDLE_SOURCE, "export const value = 1;\n"),
        (BUNDLE_OTHER, "export const other = 2;\n"),
        (
            BUNDLE_TEST,
            "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"bundles\", () => {\n  expect(readFileSync(join(__dirname, \"../dist/pkg.global.js\"), \"utf8\")).toContain(\"value\");\n});\n",
        ),
        ("lone/package.json", r#"{"name":"lone","private":true}"#),
        ("lone/.gitignore", "dist\n"),
        (UNPROVEN_SOURCE, "export const value = 1;\n"),
        (
            UNPROVEN_TEST,
            "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"bundles\", () => {\n  expect(readFileSync(join(__dirname, \"../dist/lone.global.js\"), \"utf8\")).toContain(\"value\");\n});\n",
        ),
    ]
}

#[test]
fn bundle_with_another_name_selects_the_test_for_the_entry_of_the_build_config() {
    let repository = repository(&bundle_files());
    let files = selected(repository.path(), BUNDLE_SOURCE);
    assert!(files.contains(BUNDLE_TEST), "selected: {files:?}");
}

#[test]
fn bundle_with_another_name_does_not_select_the_test_for_another_source() {
    let repository = repository(&bundle_files());
    let files = selected(repository.path(), BUNDLE_OTHER);
    assert!(!files.contains(BUNDLE_TEST), "selected: {files:?}");
}

#[test]
fn bundle_without_proof_gives_a_diagnostic_with_file_and_line() {
    let repository = repository(&bundle_files());
    let envelope = envelope(repository.path(), UNPROVEN_SOURCE);
    let found = envelope["errors"].as_array().is_some_and(|errors| {
        errors
            .iter()
            .any(|error| error["file"] == UNPROVEN_TEST && error["line"] == 5)
    });
    assert!(
        found,
        "no diagnostic with file and line: {}",
        envelope["errors"]
    );
}

const CHECKER_TEST: &str = "check/test/types.test.ts";
const CHECKER_TYPES: &str = "check/src/shape.ts";
const CHECKER_UNRELATED: &str = "check/src/unrelated.ts";

fn checker_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("check/package.json", r#"{"name":"check","private":true}"#),
        (CHECKER_TYPES, "export interface Shape {\n  sides: number;\n}\n"),
        (CHECKER_UNRELATED, "export const unrelated = 1;\n"),
        (
            "check/test/fixtures/tsconfig.json",
            r#"{"compilerOptions":{"noEmit":true,"strict":true},"include":["program.ts"]}"#,
        ),
        (
            "check/test/fixtures/program.ts",
            "import type { Shape } from \"../../src/shape\";\nexport const square: Shape = { sides: 4 };\n",
        ),
        (
            CHECKER_TEST,
            "import { execSync } from \"node:child_process\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"checks the program\", () => {\n  const output = execSync(\"tsc -p tsconfig.json\", { cwd: join(__dirname, \"fixtures\") });\n  expect(output.toString()).toBe(\"\");\n});\n",
        ),
    ]
}

#[test]
fn type_checker_test_depends_on_a_file_that_the_program_imports_as_a_type() {
    let repository = repository(&checker_files());
    let files = selected(repository.path(), CHECKER_TYPES);
    assert!(files.contains(CHECKER_TEST), "selected: {files:?}");
}

#[test]
fn type_checker_test_ignores_a_file_that_the_program_does_not_import() {
    let repository = repository(&checker_files());
    let files = selected(repository.path(), CHECKER_UNRELATED);
    assert!(!files.contains(CHECKER_TEST), "selected: {files:?}");
}

const TEMPLATE_SPEC: &str = "tpl/e2e/hero.spec.ts";
const TEMPLATE_BASELINE: &str = "tpl/e2e/__baselines__/hero.spec.ts/hero.png";
const TEMPLATE_OTHER_BASELINE: &str = "tpl/e2e/__baselines__/hero.spec.ts/other.png";
const DIRECTORY_SPEC: &str = "dir/e2e/card.spec.ts";
const DIRECTORY_BASELINE: &str = "dir/shots/card.spec.ts-snapshots/card-chromium-linux.png";
const DYNAMIC_SPEC: &str = "dyn/e2e/menu.spec.ts";
const DYNAMIC_BASELINE: &str = "dyn/images/anywhere/menu.png";
const RESOLVER_TEST: &str = "res/tests/badge.test.ts";
const RESOLVER_BASELINE: &str = "res/refs/badge-chromium-linux.png";

fn spec_source(name: &str) -> String {
    format!(
        "import {{ expect, test }} from \"@playwright/test\";\ntest(\"t\", async ({{ page }}) => {{\n  await expect(page).toHaveScreenshot(\"{name}\");\n}});\n"
    )
}

fn config_files() -> Vec<(String, String)> {
    let package = |name: &str| {
        (
            format!("{name}/package.json"),
            format!("{{\"name\":\"{name}\"}}"),
        )
    };
    vec![
        package("tpl"),
        (
            "tpl/playwright.config.ts".into(),
            "export default {\n  testDir: \"./e2e\",\n  snapshotPathTemplate: \"{testDir}/__baselines__/{testFilePath}/{arg}{ext}\",\n};\n".into(),
        ),
        (TEMPLATE_SPEC.into(), spec_source("hero.png")),
        (TEMPLATE_BASELINE.into(), "baseline".into()),
        (TEMPLATE_OTHER_BASELINE.into(), "baseline".into()),
        package("dir"),
        (
            "dir/playwright.config.ts".into(),
            "export default {\n  testDir: \"./e2e\",\n  snapshotDir: \"./shots\",\n};\n".into(),
        ),
        (DIRECTORY_SPEC.into(), spec_source("card.png")),
        (DIRECTORY_BASELINE.into(), "baseline".into()),
        package("dyn"),
        (
            "dyn/playwright.config.ts".into(),
            "import { template } from \"./template\";\nexport default {\n  testDir: \"./e2e\",\n  snapshotPathTemplate: template(),\n};\n".into(),
        ),
        ("dyn/template.ts".into(), "export const template = () => \"images/{arg}{ext}\";\n".into()),
        (DYNAMIC_SPEC.into(), spec_source("menu.png")),
        (DYNAMIC_BASELINE.into(), "baseline".into()),
        package("res"),
        (
            "res/vitest.config.ts".into(),
            "export default {\n  test: { browser: { expect: { toMatchScreenshot: { resolveScreenshotPath: ({ arg, ext }) => `refs/${arg}-chromium-linux${ext}` } } } },\n};\n".into(),
        ),
        (
            RESOLVER_TEST.into(),
            "import { expect, test } from \"vitest\";\nimport { page } from \"@vitest/browser/context\";\ntest(\"badge\", async () => {\n  await expect(page.getByRole(\"main\")).toMatchScreenshot(\"badge\");\n});\n".into(),
        ),
        (RESOLVER_BASELINE.into(), "baseline".into()),
    ]
}

fn config_repository() -> TempDir {
    let files = config_files();
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_str()))
        .collect();
    repository(&borrowed)
}

#[test]
fn static_snapshot_path_template_selects_the_spec_that_names_the_baseline() {
    let repository = config_repository();
    let files = selected(repository.path(), TEMPLATE_BASELINE);
    assert!(files.contains(TEMPLATE_SPEC), "selected: {files:?}");
    let other = selected(repository.path(), TEMPLATE_OTHER_BASELINE);
    assert!(!other.contains(TEMPLATE_SPEC), "selected: {other:?}");
}

#[test]
fn snapshot_dir_of_the_config_selects_the_spec_that_names_the_baseline() {
    let repository = config_repository();
    let files = selected(repository.path(), DIRECTORY_BASELINE);
    assert!(files.contains(DIRECTORY_SPEC), "selected: {files:?}");
}

#[test]
fn dynamic_snapshot_path_template_selects_the_spec_for_each_image_of_the_package() {
    let repository = config_repository();
    let files = selected(repository.path(), DYNAMIC_BASELINE);
    assert!(files.contains(DYNAMIC_SPEC), "selected: {files:?}");
}

#[test]
fn resolve_screenshot_path_selects_the_test_for_each_image_of_the_package() {
    let repository = config_repository();
    let files = selected(repository.path(), RESOLVER_BASELINE);
    assert!(files.contains(RESOLVER_TEST), "selected: {files:?}");
}

const KEEP_TEST: &str = "keep/test/entry.test.ts";
const KEEP_SOURCE: &str = "keep/src/index.ts";
const KEEP_OTHER: &str = "keep/src/other.ts";

fn keep_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "keep/package.json",
            r#"{"name":"keep","private":true,"main":"dist/index.js","unpkg":"dist/index.global.js"}"#,
        ),
        ("keep/.gitignore", "dist\n"),
        (KEEP_SOURCE, "export const value = 1;\n"),
        (KEEP_OTHER, "export const other = 2;\n"),
        (
            KEEP_TEST,
            "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nimport { value } from \"../dist/index.js\";\nit(\"reads the entry\", () => {\n  expect(value).toBe(1);\n  expect(readFileSync(join(__dirname, \"../dist/index.js\"), \"utf8\")).toContain(\"value\");\n});\n",
        ),
        ("named/package.json", r#"{"name":"named","private":true,"unpkg":"dist/named.global.js"}"#),
        ("named/.gitignore", "dist\n"),
        ("named/src/index.ts", "export const entry = 1;\n"),
        ("named/src/named.global.ts", "export const named = 1;\n"),
        (
            "named/test/bundle.test.ts",
            "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nimport { expect, it } from \"vitest\";\nit(\"reads\", () => {\n  expect(readFileSync(join(__dirname, \"../dist/named.global.js\"), \"utf8\")).toContain(\"x\");\n});\n",
        ),
        ("kept/package.json", r#"{"name":"kept","private":true,"unpkg":"dist/kept.global.js"}"#),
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
fn import_that_the_build_output_reducer_resolves_keeps_its_edge() {
    let repository = repository(&keep_files());
    let files = selected(repository.path(), KEEP_SOURCE);
    assert!(files.contains(KEEP_TEST), "selected: {files:?}");
    let other = selected(repository.path(), KEEP_OTHER);
    assert!(!other.contains(KEEP_TEST), "selected: {other:?}");
}

#[test]
fn bundle_with_a_source_of_its_own_name_keeps_that_edge_and_adds_no_entry_edge() {
    let repository = repository(&keep_files());
    let named = selected(repository.path(), "named/src/named.global.ts");
    assert!(
        named.contains("named/test/bundle.test.ts"),
        "selected: {named:?}"
    );
    let entry = selected(repository.path(), "named/src/index.ts");
    assert!(
        !entry.contains("named/test/bundle.test.ts"),
        "selected: {entry:?}"
    );
}

#[test]
fn bundle_that_exists_on_disk_keeps_its_literal_edge_and_adds_no_entry_edge() {
    let repository = repository(&keep_files());
    let literal = selected(repository.path(), "kept/dist/kept.global.js");
    assert!(
        literal.contains("kept/test/bundle.test.ts"),
        "selected: {literal:?}"
    );
    let entry = selected(repository.path(), "kept/src/index.ts");
    assert!(
        !entry.contains("kept/test/bundle.test.ts"),
        "selected: {entry:?}"
    );
}

const UNLINKED_COUNT: usize = 27;

fn unlinked_files() -> Vec<(String, String)> {
    let mut files = vec![
        (
            "many/package.json".to_string(),
            r#"{"name":"many","private":true}"#.to_string(),
        ),
        ("many/.gitignore".to_string(), "dist\n".to_string()),
        (
            "many/src/main.ts".to_string(),
            "export const value = 1;\n".to_string(),
        ),
    ];
    for index in 0..UNLINKED_COUNT {
        files.push((
            format!("many/test/t{index:02}.test.ts"),
            format!("import {{ readFileSync }} from \"node:fs\";\nimport {{ join }} from \"node:path\";\nimport {{ expect, it }} from \"vitest\";\nit(\"bundles\", () => {{\n  expect(readFileSync(join(__dirname, \"../dist/out{index:02}.global.js\"), \"utf8\")).toContain(\"value\");\n}});\n"),
        ));
    }
    files
}

fn unlinked_repository() -> TempDir {
    let files = unlinked_files();
    let borrowed: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, content)| (path.as_str(), content.as_str()))
        .collect();
    repository(&borrowed)
}

fn envelope_with(root: &Path, changed: &str, extra: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .args(extra)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn unlinked_errors(envelope: &serde_json::Value) -> Vec<&serde_json::Value> {
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter(|error| {
            error["message"]
                .as_str()
                .is_some_and(|message| message.contains("cannot link"))
        })
        .collect()
}

#[test]
fn many_unlinked_outputs_give_one_line_with_the_count_and_the_first_three_places() {
    let repository = unlinked_repository();
    let envelope = envelope(repository.path(), "many/src/main.ts");
    let lines = unlinked_errors(&envelope);
    assert_eq!(lines.len(), 1, "errors: {}", envelope["errors"]);
    let message = lines[0]["message"].as_str().expect("a message");
    assert!(message.contains("27"), "message: {message}");
    for index in 0..3 {
        let place = format!("many/test/t{index:02}.test.ts:5");
        assert!(message.contains(&place), "message: {message}");
    }
    assert!(
        !message.contains("many/test/t03.test.ts"),
        "message: {message}"
    );
}

#[test]
fn detailed_output_lists_each_unlinked_place() {
    let repository = unlinked_repository();
    let envelope = envelope_with(repository.path(), "many/src/main.ts", &["--explain"]);
    let lines = unlinked_errors(&envelope);
    assert_eq!(
        lines.len(),
        UNLINKED_COUNT + 1,
        "errors: {}",
        envelope["errors"]
    );
    let files: BTreeSet<&str> = lines
        .iter()
        .filter_map(|line| line["file"].as_str())
        .collect();
    assert_eq!(files.len(), UNLINKED_COUNT, "files: {files:?}");
}
