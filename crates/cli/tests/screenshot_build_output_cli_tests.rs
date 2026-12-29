use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const PLAYWRIGHT_SPEC: &str = "app/e2e/home.spec.ts";
const PLAYWRIGHT_BASELINE: &str = "app/e2e/home.spec.ts-snapshots/home-chromium-linux.png";
const PLAYWRIGHT_OTHER_BASELINE: &str = "app/e2e/home.spec.ts-snapshots/footer-chromium-linux.png";
const VITEST_SPEC: &str = "app/e2e/card.test.ts";
const VITEST_BASELINE: &str = "app/e2e/__screenshots__/card.test.ts/card-chromium-linux.png";
const BUILD_TEST: &str = "lib/test/bundle.test.ts";
const BUILD_SOURCE: &str = "lib/src/index.ts";
const UNRELATED_SOURCE: &str = "lib/src/other.ts";

fn fixture_files() -> Vec<(&'static str, &'static str)> {
    vec![
        ("app/package.json", r#"{"name":"app","private":true}"#),
        (
            PLAYWRIGHT_SPEC,
            r#"import { expect, test } from "@playwright/test";

test("home", async ({ page }) => {
  await expect(page).toHaveScreenshot("home.png");
});
"#,
        ),
        (PLAYWRIGHT_BASELINE, "baseline"),
        (PLAYWRIGHT_OTHER_BASELINE, "baseline"),
        (
            VITEST_SPEC,
            r#"import { expect, test } from "vitest";
import { page } from "@vitest/browser/context";

test("card", async () => {
  await expect(page.getByRole("main")).toMatchScreenshot("card");
});
"#,
        ),
        (VITEST_BASELINE, "baseline"),
        (
            "lib/package.json",
            r#"{"name":"lib","private":true,"main":"dist/index.js"}"#,
        ),
        ("lib/.gitignore", "dist\n"),
        (BUILD_SOURCE, "export const value = 1;\n"),
        (UNRELATED_SOURCE, "export const other = 2;\n"),
        (
            BUILD_TEST,
            r#"import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

it("bundles the entry", () => {
  expect(readFileSync(join(__dirname, "../dist/index.js"), "utf8")).toContain("value");
});
"#,
        ),
    ]
}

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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in fixture_files() {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn selected(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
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

#[test]
fn screenshot_playwright_baseline_selects_the_spec_that_names_it() {
    let repository = repository();
    let files = selected(repository.path(), PLAYWRIGHT_BASELINE);
    assert!(files.contains(PLAYWRIGHT_SPEC), "selected: {files:?}");
}

#[test]
fn screenshot_playwright_baseline_of_another_name_does_not_select_the_spec() {
    let repository = repository();
    let files = selected(repository.path(), PLAYWRIGHT_OTHER_BASELINE);
    assert!(!files.contains(PLAYWRIGHT_SPEC), "selected: {files:?}");
}

#[test]
fn screenshot_vitest_baseline_selects_the_test_that_names_it() {
    let repository = repository();
    let files = selected(repository.path(), VITEST_BASELINE);
    assert!(files.contains(VITEST_SPEC), "selected: {files:?}");
}

#[test]
fn screenshot_baseline_does_not_select_the_spec_of_another_folder() {
    let repository = repository();
    let files = selected(repository.path(), VITEST_BASELINE);
    assert!(!files.contains(PLAYWRIGHT_SPEC), "selected: {files:?}");
}

#[test]
fn build_output_read_selects_the_test_for_a_changed_source() {
    let repository = repository();
    let files = selected(repository.path(), BUILD_SOURCE);
    assert!(files.contains(BUILD_TEST), "selected: {files:?}");
}

#[test]
fn build_output_read_does_not_select_the_test_for_another_source() {
    let repository = repository();
    let files = selected(repository.path(), UNRELATED_SOURCE);
    assert!(!files.contains(BUILD_TEST), "selected: {files:?}");
}
