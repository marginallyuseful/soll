use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const STORIES_TEST: &str = "packages/ui/test/stories.test.ts";
const MARKS_TEST: &str = "packages/ui/test/marks.test.ts";
const STYLES_TEST: &str = "packages/app/test/bundle/styles.test.ts";
const ENTRY_TEST: &str = "packages/app/test/bundle/entry.test.ts";
const UNRELATED: &str = "packages/other/src/unrelated.ts";
const KIT_TESTS: [&str; 3] = [
    "packages/kit/test/alpha.test.ts",
    "packages/kit/test/beta.test.ts",
    "packages/kit/test/gamma.test.ts",
];
const KIT_UNRELATED: &str = "packages/kit/src/unrelated.ts";
const KIT_FIXTURE: &str = "packages/kit/fixtures/data.json";
const ROOT_TEST: &str = "e2e/specs/pages.spec.ts";

const STORIES_TEST_SOURCE: &str = r#"import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";

const PACKAGE = fileURLToPath(new URL("..", import.meta.url));

it("every story has a title", () => {
  const stories = readdirSync(join(PACKAGE, "src"), { recursive: true })
    .map(String)
    .filter((file) => file.endsWith(".stories.tsx"));
  for (const file of stories) {
    expect(readFileSync(join(PACKAGE, "src", file), "utf8")).toContain("title:");
  }
});
"#;

const MARKS_TEST_SOURCE: &str = r#"import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";

const SOURCE = new URL("../src", import.meta.url);

function walk(directory: string): string[] {
  return readdirSync(directory, { recursive: true })
    .map(String)
    .filter((file) => file.endsWith(".css") || file.endsWith(".tsx"))
    .map((file) => join(directory, file));
}

it("every marker has an entry", () => {
  const marks = walk(SOURCE.pathname).flatMap((file) =>
    [...readFileSync(file, "utf8").matchAll(/@mark (\w+)/g)].map((match) => match[1]),
  );
  const entries = readFileSync(new URL("../MARKS.md", import.meta.url), "utf8");
  for (const mark of marks) {
    expect(entries).toContain(mark);
  }
});
"#;

const CLIENT_SOURCE: &str = r#"import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const DIST = join(process.cwd(), "dist");

export function outputs(): string[] {
  return readdirSync(DIST).map((file) => readFileSync(join(DIST, file), "utf8"));
}
"#;

const STYLES_TEST_SOURCE: &str = r#"import { readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, it } from "vitest";
import { outputs } from "./client";

it("the bundle keeps every css file", () => {
  const css = readdirSync(join(process.cwd(), "src"), { recursive: true })
    .map(String)
    .filter((file) => file.endsWith(".css"));
  expect(outputs().length).toBeGreaterThanOrEqual(css.length);
});
"#;

const ENTRY_TEST_SOURCE: &str = r#"import { fileURLToPath } from "node:url";
import { build } from "vite";
import { expect, it } from "vitest";

const WINDOW = "src/shell/Window.tsx";
const SETTINGS = "src/shell/Settings.tsx";

function host(modules: string[]): string {
  return modules
    .map((module) => fileURLToPath(new URL(`../../${module}`, import.meta.url)))
    .map((path, index) => `import * as m${index} from ${JSON.stringify(path)};`)
    .join("\n");
}

it("the bundle keeps the named pages", async () => {
  const output = await build({ write: false, plugins: [{ name: "host", load: () => host([WINDOW, SETTINGS]) }] });
  expect(JSON.stringify(output)).toContain("Window");
});
"#;

const KIT_HELPER_SOURCE: &str = r#"import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

export const DATA = readFileSync(join(process.cwd(), "fixtures", "data.json"), "utf8");

export function listing(directory: string): string[] {
  return readdirSync(directory);
}
"#;

const KIT_TEST_SOURCE: &str = r#"import { expect, it } from "vitest";
import { listing } from "./support/files";

it("lists a directory", () => {
  expect(listing(process.cwd())).toBeDefined();
});
"#;

const ROOT_TEST_SOURCE: &str = r#"import { readdirSync } from "node:fs";
import { expect, it } from "vitest";

const SPECS = String(process.env.SPECS_DIRECTORY);

it("every spec has a page", () => {
  expect(readdirSync(SPECS, { recursive: true }).length).toBeGreaterThan(0);
});
"#;

fn fixture_files() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "packages/kit/package.json",
            r#"{ "name": "@acme/kit", "version": "1.0.0" }"#,
        ),
        ("packages/kit/src/used.ts", "export const used = 1;\n"),
        (KIT_UNRELATED, "export const unrelated = 1;\n"),
        (KIT_FIXTURE, "{ \"kit\": true }\n"),
        ("packages/kit/test/support/files.ts", KIT_HELPER_SOURCE),
        (KIT_TESTS[0], KIT_TEST_SOURCE),
        (KIT_TESTS[1], KIT_TEST_SOURCE),
        (KIT_TESTS[2], KIT_TEST_SOURCE),
        (ROOT_TEST, ROOT_TEST_SOURCE),
        ("e2e/specs/data/home.json", "{ \"page\": \"home\" }\n"),
        ("infra/x.yaml", "name: infra\n"),
        ("docs/README.md", "# Docs\n"),
        (
            "package.json",
            r#"{ "name": "acme", "private": true, "workspaces": ["packages/*"] }"#,
        ),
        (
            "packages/ui/package.json",
            r#"{ "name": "@acme/ui", "version": "1.0.0" }"#,
        ),
        (
            "packages/ui/src/Button.tsx",
            "import \"./button.css\";\nexport const Button = () => null;\n",
        ),
        (
            "packages/ui/src/button.css",
            "/* @mark button */\n.button { color: red; }\n",
        ),
        (
            "packages/ui/src/Button.stories.tsx",
            "import { Button } from \"./Button\";\nexport default { title: \"Button\", component: Button };\n",
        ),
        (
            "packages/ui/src/card/Card.stories.tsx",
            "export default { title: \"Card\" };\n",
        ),
        ("packages/ui/MARKS.md", "# Marks\n\n- button\n"),
        (STORIES_TEST, STORIES_TEST_SOURCE),
        (MARKS_TEST, MARKS_TEST_SOURCE),
        (
            "packages/theme/package.json",
            r#"{ "name": "@acme/theme", "version": "1.0.0" }"#,
        ),
        (
            "packages/theme/src/colors.module.css",
            ".primary { color: blue; }\n",
        ),
        (
            "packages/pages/package.json",
            r#"{ "name": "@acme/pages", "version": "1.0.0", "main": "src/index.ts" }"#,
        ),
        (
            "packages/pages/src/index.ts",
            "export { homeTitle } from \"./home\";\n",
        ),
        (
            "packages/pages/src/home.ts",
            "export const homeTitle = \"Home\";\n",
        ),
        (
            "packages/app/package.json",
            r#"{ "name": "@acme/app", "version": "1.0.0", "dependencies": { "@acme/theme": "1.0.0", "@acme/pages": "1.0.0" } }"#,
        ),
        (
            "packages/app/src/main.tsx",
            "import styles from \"@acme/theme/src/colors.module.css\";\nexport const primary = styles.primary;\n",
        ),
        (
            "packages/app/src/shell/Window.tsx",
            "import { homeTitle } from \"@acme/pages\";\nexport const Window = () => homeTitle;\n",
        ),
        (
            "packages/app/src/shell/Settings.tsx",
            "export const Settings = () => null;\n",
        ),
        ("packages/app/test/bundle/client.ts", CLIENT_SOURCE),
        (STYLES_TEST, STYLES_TEST_SOURCE),
        (ENTRY_TEST, ENTRY_TEST_SOURCE),
        (
            "packages/other/package.json",
            r#"{ "name": "@acme/other", "version": "1.0.0" }"#,
        ),
        (UNRELATED, "export const unrelated = 1;\n"),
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
    selected_with(root, changed, &[])
}

fn selected_with(root: &Path, changed: &str, extra: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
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

fn assert_selects(root: &Path, changed: &str, test: &str) {
    let files = selected(root, changed);
    assert!(
        files.contains(test),
        "{changed} does not select {test}; selected: {files:?}"
    );
}

fn assert_does_not_select(root: &Path, changed: &str, test: &str) {
    let files = selected(root, changed);
    assert!(
        !files.contains(test),
        "{changed} selects {test}; selected: {files:?}"
    );
}

fn add_file(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a new file");
    git(root, &["add", path]);
}

#[test]
fn test_inputs_story_scan_selects_the_test_for_a_changed_story() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "packages/ui/src/card/Card.stories.tsx",
        STORIES_TEST,
    );
}

#[test]
fn test_inputs_story_scan_selects_the_test_for_an_added_story() {
    let repository = repository();
    let added = "packages/ui/src/menu/Menu.stories.tsx";
    add_file(
        repository.path(),
        added,
        "export default { title: \"Menu\" };\n",
    );
    assert_selects(repository.path(), added, STORIES_TEST);
}

#[test]
fn test_inputs_marker_scan_selects_the_test_for_a_changed_css_file() {
    let repository = repository();
    assert_selects(repository.path(), "packages/ui/src/button.css", MARKS_TEST);
}

#[test]
fn test_inputs_marker_scan_selects_the_test_for_a_changed_markdown_file() {
    let repository = repository();
    assert_selects(repository.path(), "packages/ui/MARKS.md", MARKS_TEST);
}

#[test]
fn test_inputs_css_module_change_selects_its_importer() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "packages/theme/src/colors.module.css",
        "packages/app/src/main.tsx",
    );
}

#[test]
fn test_inputs_bundle_scan_selects_the_test_for_a_css_module_of_another_package() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "packages/theme/src/colors.module.css",
        STYLES_TEST,
    );
}

#[test]
fn test_inputs_named_page_change_selects_its_importer() {
    let repository = repository();
    assert_selects(
        repository.path(),
        "packages/pages/src/home.ts",
        "packages/app/src/shell/Window.tsx",
    );
}

#[test]
fn test_inputs_bundled_pages_select_the_test_for_a_module_of_another_package() {
    let repository = repository();
    assert_selects(repository.path(), "packages/pages/src/home.ts", ENTRY_TEST);
}

#[test]
fn test_inputs_unrelated_change_selects_no_input_test() {
    let repository = repository();
    for test in [STORIES_TEST, MARKS_TEST, STYLES_TEST, ENTRY_TEST] {
        assert_does_not_select(repository.path(), UNRELATED, test);
    }
}

#[test]
fn test_inputs_unrelated_change_is_selected_itself() {
    let repository = repository();
    assert_selects(repository.path(), UNRELATED, UNRELATED);
}

#[test]
fn test_inputs_helper_scan_selects_no_test_for_an_unrelated_file_of_the_package() {
    let repository = repository();
    for test in KIT_TESTS {
        assert_does_not_select(repository.path(), KIT_UNRELATED, test);
    }
}

#[test]
fn test_inputs_helper_literal_selects_each_importing_test() {
    let repository = repository();
    for test in KIT_TESTS {
        assert_selects(repository.path(), KIT_FIXTURE, test);
    }
}

#[test]
fn test_inputs_root_package_scan_selects_no_test_for_a_file_of_another_top_level_directory() {
    let repository = repository();
    for changed in ["infra/x.yaml", "docs/README.md"] {
        assert_does_not_select(repository.path(), changed, ROOT_TEST);
    }
}

#[test]
fn test_inputs_root_package_scan_selects_the_test_for_a_file_of_its_directory_tree() {
    let repository = repository();
    assert_selects(repository.path(), "e2e/specs/data/home.json", ROOT_TEST);
}

const LIT_DOCS_TEST: &str = "packages/lit/test/docs.test.ts";
const LIT_SRC_TEST: &str = "packages/lit/test/src.test.ts";
const LIT_DATA_TEST: &str = "packages/lit/test/data.test.ts";
const LIT_DIRECTORY_TEST: &str = "packages/lit/test/directory.test.ts";
const LIT_MAKE_TEST: &str = "packages/lit/test/make.test.ts";
const LIT_SEED_TESTS: [&str; 2] = [
    "packages/lit/test/seed/first.test.ts",
    "packages/lit/test/seed/second.test.ts",
];
const LIT_THIRD_TEST: &str = "packages/lit/test/seed/third.test.ts";
const LIT_GUIDE: &str = "docs/guide.md";
const LIT_DATA_FIXTURE: &str = "packages/lit/fixtures/data.json";
const LIT_PACKAGE_NAME_TEST: &str = "packages/lit/test/package-name.test.ts";
const LIT_ROOT_RELATIVE_TEST: &str = "packages/lit/test/root-relative.test.ts";
const LIT_PARENT_TEST: &str = "packages/lit/test/parent.test.ts";
const LIT_UNRELATED: &str = "packages/lit/src/unrelated.ts";
const LIT_PACKAGE_LITERAL_TESTS: [(&str, &str); 2] = [
    ("packages/lit/test/dot/dot.test.ts", "./"),
    ("packages/lit/test/parent-url.test.ts", "../"),
];
const LIT_PACKAGE_READ_TESTS: [&str; 2] = [
    "packages/lit/test/read-dot.test.ts",
    "packages/lit/test/read-parent-url.test.ts",
];
const LIT_NON_RESOLVING_TESTS: [(&str, &str); 6] = [
    ("packages/lit/test/empty.test.ts", ""),
    (
        "packages/lit/test/url.test.ts",
        "https://example.invalid/docs/guide.md",
    ),
    ("packages/lit/test/absolute.test.ts", "/docs/guide.md"),
    (
        "packages/lit/test/above-root.test.ts",
        "../../../../docs/guide.md",
    ),
    ("packages/lit/test/bare-name.test.ts", "guide.md"),
    (
        "packages/lit/test/too-long.test.ts",
        "fixtures/data.json/fixtures/data.json/fixtures/data.json/fixtures/data.json/fixtures/data.json/fixtures/data.json/fixtures/data.json",
    ),
];

fn literal_test_source(literal: &str) -> String {
    format!(
        "import {{ expect, it }} from \"vitest\";\n\nit(\"uses a literal\", () => {{\n  expect({literal:?}).toBeDefined();\n}});\n"
    )
}

const LIT_PARENT_URL_SOURCE: &str = "import { expect, it } from \"vitest\";\n\nconst ROOT = new URL(\"../\", import.meta.url);\n\nit(\"has a root\", () => {\n  expect(ROOT).toBeDefined();\n});\n";

const LIT_READ_DOT_SOURCE: &str = "import { readdirSync } from \"node:fs\";\nimport { expect, it } from \"vitest\";\n\nit(\"lists the package\", () => {\n  expect(readdirSync(\"./\")).toBeDefined();\n});\n";

const LIT_READ_PARENT_URL_SOURCE: &str = "import { readdirSync } from \"node:fs\";\nimport { expect, it } from \"vitest\";\n\nit(\"lists the package\", () => {\n  expect(readdirSync(new URL(\"../\", import.meta.url))).toBeDefined();\n});\n";

const LIT_SEED_HELPER_SOURCE: &str = "export const ROOT = \"test\";\n";

const LIT_SEED_TEST_SOURCE: &str = "import { expect, it } from \"vitest\";\nimport { ROOT } from \"../support/seed\";\n\nit(\"has a root\", () => {\n  expect(ROOT).toBeDefined();\n});\n";

fn literal_repository() -> TempDir {
    let repository = repository();
    let root = repository.path();
    add_file(
        root,
        "packages/lit/package.json",
        r#"{ "name": "@acme/lit", "version": "1.0.0" }"#,
    );
    add_file(root, "packages/lit/src/used.ts", "export const used = 1;\n");
    add_file(
        root,
        "packages/lit/src/unrelated.ts",
        "export const unrelated = 1;\n",
    );
    add_file(
        root,
        "packages/lit/fixtures/data.json",
        "{ \"lit\": true }\n",
    );
    add_file(
        root,
        "packages/lit/fixtures/extra.json",
        "{ \"extra\": 1 }\n",
    );
    add_file(root, "packages/lit/test/Makefile", "all:\n");
    add_file(root, "docs/guide.md", "# Guide\n");
    for (path, literal) in [
        (LIT_DOCS_TEST, "docs"),
        (LIT_SRC_TEST, "src"),
        (LIT_DATA_TEST, "fixtures/data.json"),
        (LIT_DIRECTORY_TEST, "./fixtures"),
        (LIT_MAKE_TEST, "Makefile"),
    ] {
        add_file(root, path, &literal_test_source(literal));
    }
    add_file(
        root,
        "packages/lit/test/support/seed.ts",
        LIT_SEED_HELPER_SOURCE,
    );
    for path in LIT_SEED_TESTS {
        add_file(root, path, LIT_SEED_TEST_SOURCE);
    }
    add_file(root, LIT_THIRD_TEST, "export {};\n");
    for (path, literal) in [
        (LIT_PACKAGE_NAME_TEST, "@acme/lit/fixtures/data.json"),
        (LIT_ROOT_RELATIVE_TEST, "docs/guide.md"),
        (LIT_PARENT_TEST, "../fixtures/data.json"),
    ] {
        add_file(root, path, &literal_test_source(literal));
    }
    for (path, literal) in LIT_NON_RESOLVING_TESTS {
        add_file(root, path, &literal_test_source(literal));
    }
    add_file(
        root,
        LIT_PACKAGE_LITERAL_TESTS[0].0,
        &literal_test_source(LIT_PACKAGE_LITERAL_TESTS[0].1),
    );
    add_file(root, LIT_PACKAGE_LITERAL_TESTS[1].0, LIT_PARENT_URL_SOURCE);
    add_file(root, LIT_PACKAGE_READ_TESTS[0], LIT_READ_DOT_SOURCE);
    add_file(root, LIT_PACKAGE_READ_TESTS[1], LIT_READ_PARENT_URL_SOURCE);
    repository
}

#[test]
fn test_inputs_bare_word_docs_selects_no_test_for_a_file_under_docs() {
    let repository = literal_repository();
    assert_does_not_select(repository.path(), "docs/guide.md", LIT_DOCS_TEST);
}

#[test]
fn test_inputs_bare_word_src_selects_no_test_for_an_unrelated_file_under_src() {
    let repository = literal_repository();
    assert_does_not_select(
        repository.path(),
        "packages/lit/src/unrelated.ts",
        LIT_SRC_TEST,
    );
}

#[test]
fn test_inputs_bare_word_test_in_a_helper_selects_no_importer_for_a_third_test() {
    let repository = literal_repository();
    for test in LIT_SEED_TESTS {
        assert_does_not_select(repository.path(), LIT_THIRD_TEST, test);
    }
}

#[test]
fn test_inputs_slash_literal_selects_the_test_for_its_file() {
    let repository = literal_repository();
    assert_selects(
        repository.path(),
        "packages/lit/fixtures/data.json",
        LIT_DATA_TEST,
    );
}

#[test]
fn test_inputs_dot_slash_directory_literal_selects_the_test_for_a_file_under_it() {
    let repository = literal_repository();
    assert_selects(
        repository.path(),
        "packages/lit/fixtures/extra.json",
        LIT_DIRECTORY_TEST,
    );
}

#[test]
fn test_inputs_bare_word_naming_a_file_selects_the_test_for_that_file() {
    let repository = literal_repository();
    assert_selects(
        repository.path(),
        "packages/lit/test/Makefile",
        LIT_MAKE_TEST,
    );
}

#[test]
fn test_inputs_package_name_literal_selects_the_test_for_a_file_of_that_package() {
    let repository = literal_repository();
    assert_selects(repository.path(), LIT_DATA_FIXTURE, LIT_PACKAGE_NAME_TEST);
}

#[test]
fn test_inputs_repository_relative_literal_selects_the_test_for_its_file() {
    let repository = literal_repository();
    assert_selects(repository.path(), LIT_GUIDE, LIT_ROOT_RELATIVE_TEST);
}

#[test]
fn test_inputs_parent_relative_literal_selects_the_test_for_its_file() {
    let repository = literal_repository();
    assert_selects(repository.path(), LIT_DATA_FIXTURE, LIT_PARENT_TEST);
}

#[test]
fn test_inputs_literal_that_cannot_resolve_selects_no_test() {
    let repository = literal_repository();
    for changed in [LIT_GUIDE, LIT_DATA_FIXTURE] {
        let files = selected(repository.path(), changed);
        for (test, literal) in LIT_NON_RESOLVING_TESTS {
            assert!(
                !files.contains(test),
                "{changed} selects {test} through {literal:?}; selected: {files:?}"
            );
        }
    }
}

#[test]
fn test_inputs_package_literal_selects_no_test_for_an_unrelated_file_of_the_package() {
    let repository = literal_repository();
    let files = selected(repository.path(), LIT_UNRELATED);
    for (test, literal) in LIT_PACKAGE_LITERAL_TESTS {
        assert!(
            !files.contains(test),
            "{LIT_UNRELATED} selects {test} through {literal:?}; selected: {files:?}"
        );
    }
}

#[test]
fn test_inputs_package_path_argument_selects_the_test_for_an_unrelated_file_of_the_package() {
    let repository = literal_repository();
    for test in LIT_PACKAGE_READ_TESTS {
        assert_selects(repository.path(), LIT_UNRELATED, test);
    }
}

const SPAWN_UNRELATED: &str = "packages/spawn/src/unrelated.ts";
const SPAWN_EXEC_TEST: &str = "packages/spawn/test/deep/exec.test.ts";
const SPAWN_CLASSIC_TEST: &str = "packages/spawn/test/deep/spawn.test.ts";
const SPAWN_ANCESTOR_TEST: &str = "packages/spawn/test/deep/ancestor.test.ts";

const SPAWN_EXEC_SOURCE: &str = "import { execFile } from \"node:child_process\";\nimport { fileURLToPath } from \"node:url\";\n\nconst root = fileURLToPath(new URL(\"../..\", import.meta.url));\n\nexecFile(process.execPath, [\"-e\", \"1\"], { cwd: root });\n";

const SPAWN_CLASSIC_SOURCE: &str = "import { spawn } from \"child_process\";\nimport { fileURLToPath } from \"node:url\";\n\nconst root = fileURLToPath(new URL(\"../..\", import.meta.url));\n\nspawn(process.execPath, [\"-e\", \"1\"], { cwd: root });\n";

const SPAWN_ANCESTOR_SOURCE: &str = "import { execFile } from \"node:child_process\";\nimport { fileURLToPath } from \"node:url\";\n\nconst root = fileURLToPath(new URL(\"../../..\", import.meta.url));\n\nexecFile(process.execPath, [\"-e\", \"1\"], { cwd: root });\n";

fn spawn_repository() -> TempDir {
    let repository = repository();
    let root = repository.path();
    add_file(
        root,
        "packages/spawn/package.json",
        r#"{ "name": "@acme/spawn", "version": "1.0.0" }"#,
    );
    add_file(
        root,
        "packages/spawn/src/used.ts",
        "export const used = 1;\n",
    );
    add_file(root, SPAWN_UNRELATED, "export const unrelated = 1;\n");
    add_file(root, SPAWN_EXEC_TEST, SPAWN_EXEC_SOURCE);
    add_file(root, SPAWN_CLASSIC_TEST, SPAWN_CLASSIC_SOURCE);
    add_file(root, SPAWN_ANCESTOR_TEST, SPAWN_ANCESTOR_SOURCE);
    repository
}

#[test]
fn test_inputs_exec_file_package_literal_selects_the_test_for_an_unrelated_file_of_the_package() {
    let repository = spawn_repository();
    assert_selects(repository.path(), SPAWN_UNRELATED, SPAWN_EXEC_TEST);
}

#[test]
fn test_inputs_spawn_package_literal_selects_the_test_for_an_unrelated_file_of_the_package() {
    let repository = spawn_repository();
    assert_selects(repository.path(), SPAWN_UNRELATED, SPAWN_CLASSIC_TEST);
}

#[test]
fn test_inputs_child_process_ancestor_literal_selects_no_test_for_an_unrelated_file_of_the_package()
{
    let repository = spawn_repository();
    assert_does_not_select(repository.path(), SPAWN_UNRELATED, SPAWN_ANCESTOR_TEST);
}

const MOD_MIGRATION: &str = "packages/store/db/migrations/0002_x.sql";
const MOD_STORE_TEST: &str = "packages/store/test/migrations.test.ts";
const MOD_CONSUMER_TEST: &str = "packages/consumer/test/consumer.test.ts";
const MOD_PRESETS: &str = "packages/assets/presets/recipes/presets.json";
const MOD_SERVICE_TEST: &str = "packages/assets/test/service.test.ts";
const MOD_LABELS_TEST: &str = "packages/assets/test/labels.test.ts";
const MOD_OTHER_SOURCE: &str = "packages/assets/src/other.ts";

const MOD_MIGRATIONS_SOURCE: &str = r#"import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";

function readMigrations(directory: string): string[] {
  return readdirSync(directory).map((file) => readFileSync(path.join(directory, file), "utf8"));
}

export const MIGRATIONS = readMigrations(path.join(import.meta.dirname, "..", "..", "db", "migrations"));
"#;

const MOD_PATHS_SOURCE: &str = r#"import { join } from "node:path";

const root = join(import.meta.dirname, "..");

export const recipes = join(root, "..", "presets", "recipes");
"#;

const MOD_READER_SOURCE: &str = r#"import { readFileSync } from "node:fs";
import { join } from "node:path";
import { recipes } from "./paths";

export const presets = (): string => readFileSync(join(recipes, "presets.json"), "utf8");
"#;

fn module_reads_repository() -> TempDir {
    let repository = repository();
    let root = repository.path();
    for (path, content) in [
        (
            "packages/store/package.json",
            r#"{ "name": "@acme/store", "version": "1.0.0", "main": "src/index.ts" }"#,
        ),
        (
            "packages/store/src/index.ts",
            "export { MIGRATIONS } from \"./infra/migrations\";\n",
        ),
        ("packages/store/src/infra/migrations.ts", MOD_MIGRATIONS_SOURCE),
        (
            "packages/store/db/migrations/0001_init.sql",
            "create table a (id int);\n",
        ),
        (MOD_MIGRATION, "alter table a add column b int;\n"),
        (
            MOD_STORE_TEST,
            "import { expect, it } from \"vitest\";\nimport { MIGRATIONS } from \"../src/infra/migrations\";\n\nit(\"has migrations\", () => {\n  expect(MIGRATIONS.length).toBeGreaterThan(0);\n});\n",
        ),
        (
            "packages/consumer/package.json",
            r#"{ "name": "@acme/consumer", "version": "1.0.0", "dependencies": { "@acme/store": "1.0.0" } }"#,
        ),
        (
            MOD_CONSUMER_TEST,
            "import { expect, it } from \"vitest\";\nimport { MIGRATIONS } from \"@acme/store\";\n\nit(\"sees migrations\", () => {\n  expect(MIGRATIONS.length).toBeGreaterThan(0);\n});\n",
        ),
        (
            "packages/assets/package.json",
            r#"{ "name": "@acme/assets", "version": "1.0.0" }"#,
        ),
        ("packages/assets/src/service/paths.ts", MOD_PATHS_SOURCE),
        ("packages/assets/src/service/reader.ts", MOD_READER_SOURCE),
        (MOD_OTHER_SOURCE, "export const other = 1;\n"),
        (
            "packages/assets/src/labels.ts",
            "export const KIND = \"presets/recipes\";\n",
        ),
        (MOD_PRESETS, "{ \"recipes\": [] }\n"),
        (
            "packages/assets/presets/samples/presets.json",
            "{ \"samples\": [] }\n",
        ),
        (
            MOD_SERVICE_TEST,
            "import { expect, it } from \"vitest\";\nimport { presets } from \"../src/service/reader\";\n\nit(\"reads presets\", () => {\n  expect(presets()).toBeDefined();\n});\n",
        ),
        (
            MOD_LABELS_TEST,
            "import { expect, it } from \"vitest\";\nimport { KIND } from \"../src/labels\";\n\nit(\"has a kind\", () => {\n  expect(KIND).toBeDefined();\n});\n",
        ),
    ] {
        add_file(root, path, content);
    }
    repository
}

#[test]
fn test_inputs_module_dirname_join_selects_the_importing_test_for_a_changed_data_file() {
    let repository = module_reads_repository();
    assert_selects(repository.path(), MOD_MIGRATION, MOD_STORE_TEST);
}

#[test]
fn test_inputs_module_dirname_join_selects_the_test_of_a_dependent_package() {
    let repository = module_reads_repository();
    assert_selects(repository.path(), MOD_MIGRATION, MOD_CONSUMER_TEST);
}

#[test]
fn test_inputs_module_join_on_an_unknown_base_selects_the_test_through_the_package_root() {
    let repository = module_reads_repository();
    assert_selects(repository.path(), MOD_PRESETS, MOD_SERVICE_TEST);
}

#[test]
fn test_inputs_module_directory_join_selects_no_test_for_an_unimported_source_file() {
    let repository = module_reads_repository();
    assert_selects(repository.path(), MOD_PRESETS, MOD_SERVICE_TEST);
    assert_does_not_select(repository.path(), MOD_OTHER_SOURCE, MOD_SERVICE_TEST);
}

#[test]
fn test_inputs_module_plain_string_literal_adds_no_edge() {
    let repository = module_reads_repository();
    assert_selects(repository.path(), MOD_PRESETS, MOD_SERVICE_TEST);
    assert_does_not_select(repository.path(), MOD_PRESETS, MOD_LABELS_TEST);
}

const IMPORT_TEST: &str = "packages/barrel/src/imports.test.ts";
const IMPORT_USED: &str = "packages/barrel/src/lib/a.ts";
const IMPORT_UNRELATED: &str = "packages/barrel/src/lib/unrelated.ts";

fn module_specifier_repository() -> TempDir {
    let repository = repository();
    let root = repository.path();
    for (path, content) in [
        (
            "packages/barrel/package.json",
            r#"{ "name": "@acme/barrel", "version": "1.0.0" }"#,
        ),
        (
            IMPORT_TEST,
            "import { expect, it } from \"vitest\";\nimport { a } from \"./lib\";\n\nit(\"has a\", () => {\n  expect(a).toBe(1);\n});\n",
        ),
        (
            "packages/barrel/src/lib/index.ts",
            "export { a } from \"./a\";\n",
        ),
        (IMPORT_USED, "export const a = 1;\n"),
        (IMPORT_UNRELATED, "export const unrelated = 1;\n"),
    ] {
        add_file(root, path, content);
    }
    repository
}

#[test]
fn test_inputs_import_specifier_adds_no_edge_to_an_unrelated_file_of_the_directory() {
    let repository = module_specifier_repository();
    let task = ["--task", "test"];
    let files = selected_with(repository.path(), IMPORT_USED, &task);
    assert!(
        files.contains(IMPORT_TEST),
        "{IMPORT_USED} does not select {IMPORT_TEST}; selected: {files:?}"
    );
    let files = selected_with(repository.path(), IMPORT_UNRELATED, &task);
    assert!(
        !files.contains(IMPORT_TEST),
        "{IMPORT_UNRELATED} selects {IMPORT_TEST}; selected: {files:?}"
    );
}

const ASSET_IMPORT_JSON_TEST: &str = "packages/asset/test/import-json/import-json.test.ts";
const ASSET_IMPORT_JSON: &str = "packages/asset/test/import-json/data.json";
const ASSET_REQUIRE_JSON_TEST: &str = "packages/asset/test/require-json/require-json.test.ts";
const ASSET_REQUIRE_JSON: &str = "packages/asset/test/require-json/data.json";
const ASSET_CSS_TEST: &str = "packages/asset/test/css/css.test.ts";
const ASSET_CSS: &str = "packages/asset/test/css/styles.css";
const ASSET_RAW_TEST: &str = "packages/asset/test/raw/raw.test.ts";
const ASSET_RAW: &str = "packages/asset/test/raw/a.md";
const ASSET_UNRELATED_FILES: [&str; 4] = [
    "packages/asset/test/import-json/other.json",
    "packages/asset/test/require-json/other.json",
    "packages/asset/test/css/other.css",
    "packages/asset/test/raw/b.md",
];

fn asset_specifier_repository() -> TempDir {
    let repository = repository();
    let root = repository.path();
    for (path, content) in [
        (
            "packages/asset/package.json",
            r#"{ "name": "@acme/asset", "version": "1.0.0" }"#,
        ),
        (
            ASSET_IMPORT_JSON_TEST,
            "import { expect, it } from \"vitest\";\nimport data from \"./data.json\";\n\nit(\"has data\", () => {\n  expect(data).toBeDefined();\n});\n",
        ),
        (ASSET_IMPORT_JSON, "{ \"a\": 1 }\n"),
        (
            ASSET_REQUIRE_JSON_TEST,
            "import { expect, it } from \"vitest\";\n\nconst data = require(\"./data.json\");\n\nit(\"has data\", () => {\n  expect(data).toBeDefined();\n});\n",
        ),
        (ASSET_REQUIRE_JSON, "{ \"a\": 1 }\n"),
        (
            ASSET_CSS_TEST,
            "import { expect, it } from \"vitest\";\nimport \"./styles.css\";\n\nit(\"loads styles\", () => {\n  expect(true).toBe(true);\n});\n",
        ),
        (ASSET_CSS, ".a { color: red; }\n"),
        (
            ASSET_RAW_TEST,
            "import { expect, it } from \"vitest\";\nimport text from \"./a.md?raw\";\n\nit(\"has text\", () => {\n  expect(text).toBeDefined();\n});\n",
        ),
        (ASSET_RAW, "# a\n"),
        (ASSET_UNRELATED_FILES[0], "{ \"b\": 2 }\n"),
        (ASSET_UNRELATED_FILES[1], "{ \"b\": 2 }\n"),
        (ASSET_UNRELATED_FILES[2], ".b { color: blue; }\n"),
        (ASSET_UNRELATED_FILES[3], "# b\n"),
    ] {
        add_file(root, path, content);
    }
    repository
}

fn assert_selects_for_task(root: &Path, changed: &str, test: &str, unrelated: &str) {
    let task = ["--task", "test"];
    let files = selected_with(root, changed, &task);
    assert!(
        files.contains(test),
        "{changed} does not select {test}; selected: {files:?}"
    );
    let files = selected_with(root, unrelated, &task);
    assert!(
        !files.contains(test),
        "{unrelated} selects {test}; selected: {files:?}"
    );
}

#[test]
fn test_inputs_json_import_selects_the_importing_test_for_a_changed_data_file() {
    let repository = asset_specifier_repository();
    assert_selects_for_task(
        repository.path(),
        ASSET_IMPORT_JSON,
        ASSET_IMPORT_JSON_TEST,
        ASSET_UNRELATED_FILES[0],
    );
}

#[test]
fn test_inputs_json_require_selects_the_requiring_test_for_a_changed_data_file() {
    let repository = asset_specifier_repository();
    assert_selects_for_task(
        repository.path(),
        ASSET_REQUIRE_JSON,
        ASSET_REQUIRE_JSON_TEST,
        ASSET_UNRELATED_FILES[1],
    );
}

#[test]
fn test_inputs_css_import_selects_the_importing_test_for_a_changed_stylesheet() {
    let repository = asset_specifier_repository();
    assert_selects_for_task(
        repository.path(),
        ASSET_CSS,
        ASSET_CSS_TEST,
        ASSET_UNRELATED_FILES[2],
    );
}

#[test]
fn test_inputs_raw_query_import_selects_the_importing_test_for_a_changed_markdown_file() {
    let repository = asset_specifier_repository();
    assert_selects_for_task(
        repository.path(),
        ASSET_RAW,
        ASSET_RAW_TEST,
        ASSET_UNRELATED_FILES[3],
    );
}

const WIDE_FILES: usize = 20;
const SMALL_FILES: usize = 3;
const WIDE_TASKS: [&str; 2] = ["test", "typecheck"];
const WIDE_READER_TEST: &str = "packages/wide/test/reads.test.ts";
const WIDE_LISTED_DIRECTORY: &str = "packages/wide/test/fixtures";
const WIDE_LOADER: &str = "packages/wide/src/loader.ts";
const WIDE_LOADER_TEST: &str = "packages/wide/test/loader.test.ts";
const WIDE_DATA_DIRECTORY: &str = "packages/wide/src/assets/data";

const WIDE_READER_TEST_SOURCE: &str = r#"import { readdirSync } from "node:fs";
import { expect, it } from "vitest";

it("lists the fixtures", () => {
  expect(readdirSync("./fixtures").length).toBeGreaterThan(0);
});
"#;

const WIDE_LOADER_SOURCE: &str = r#"import { readdirSync } from "node:fs";
import { join } from "node:path";

export const items = readdirSync(join(import.meta.dirname, "assets", "data"));
"#;

const WIDE_LOADER_TEST_SOURCE: &str = r#"import { expect, it } from "vitest";
import { items } from "../src/loader";

it("loads the items", () => {
  expect(items.length).toBeGreaterThan(0);
});
"#;

fn wide_file(directory: &str, index: usize) -> String {
    format!("{directory}/entry-{index:02}.json")
}

fn wide_repository() -> TempDir {
    directory_repository(WIDE_FILES)
}

fn directory_repository(files: usize) -> TempDir {
    let repository = repository();
    let root = repository.path();
    add_file(
        root,
        "packages/wide/package.json",
        r#"{ "name": "@acme/wide", "version": "1.0.0" }"#,
    );
    add_file(root, WIDE_READER_TEST, WIDE_READER_TEST_SOURCE);
    add_file(root, WIDE_LOADER, WIDE_LOADER_SOURCE);
    add_file(root, WIDE_LOADER_TEST, WIDE_LOADER_TEST_SOURCE);
    for directory in [WIDE_LISTED_DIRECTORY, WIDE_DATA_DIRECTORY] {
        for index in 0..files {
            add_file(root, &wide_file(directory, index), "{ \"entry\": true }\n");
        }
    }
    repository
}

fn assert_wide_selection(root: &Path, changed: &str, readers: &[&str]) {
    for task in WIDE_TASKS {
        let files = selected_with(root, changed, &["--task", task]);
        for reader in readers {
            assert!(
                files.contains(*reader),
                "--task {task}: {changed} does not select {reader}; selected: {files:?}"
            );
        }
    }
}

const WIDE_DIRECTORIES: [(&str, &[&str]); 2] = [
    (WIDE_LISTED_DIRECTORY, &[WIDE_READER_TEST]),
    (WIDE_DATA_DIRECTORY, &[WIDE_LOADER, WIDE_LOADER_TEST]),
];

#[test]
fn test_inputs_wide_directory_change_of_a_file_selects_the_reader() {
    let repository = wide_repository();
    for (directory, readers) in WIDE_DIRECTORIES {
        assert_wide_selection(repository.path(), &wide_file(directory, 7), readers);
    }
}

#[test]
fn test_inputs_wide_directory_added_file_selects_the_reader() {
    let repository = wide_repository();
    for (directory, readers) in WIDE_DIRECTORIES {
        let added = wide_file(directory, WIDE_FILES);
        add_file(repository.path(), &added, "{ \"entry\": true }\n");
        assert_wide_selection(repository.path(), &added, readers);
    }
}

#[test]
fn test_inputs_wide_directory_deleted_file_selects_the_reader() {
    let repository = wide_repository();
    for (directory, readers) in WIDE_DIRECTORIES {
        let deleted = wide_file(directory, 3);
        git(repository.path(), &["rm", "--quiet", "--force", &deleted]);
        assert_wide_selection(repository.path(), &deleted, readers);
    }
}

#[test]
fn test_inputs_wide_directory_change_of_an_unrelated_file_selects_no_reader() {
    let repository = wide_repository();
    for task in WIDE_TASKS {
        let files = selected_with(repository.path(), UNRELATED, &["--task", task]);
        for reader in [WIDE_READER_TEST, WIDE_LOADER, WIDE_LOADER_TEST] {
            assert!(
                !files.contains(reader),
                "--task {task}: {UNRELATED} selects {reader}; selected: {files:?}"
            );
        }
    }
}

#[test]
fn test_inputs_small_directory_change_of_a_file_selects_the_reader() {
    let repository = directory_repository(SMALL_FILES);
    for (directory, readers) in WIDE_DIRECTORIES {
        assert_wide_selection(repository.path(), &wide_file(directory, 1), readers);
    }
}

#[test]
fn test_inputs_small_directory_deleted_file_selects_the_reader() {
    let repository = directory_repository(SMALL_FILES);
    for (directory, readers) in WIDE_DIRECTORIES {
        let deleted = wide_file(directory, 1);
        git(repository.path(), &["rm", "--quiet", "--force", &deleted]);
        assert_wide_selection(repository.path(), &deleted, readers);
    }
}

const DELETED_MODULE: &str = "packages/wide/src/assets/data/format.ts";
const DELETED_MODULE_IMPORTER: &str = "packages/wide/src/consumer.ts";

fn affected_envelope(root: &Path, changed: &str) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

#[test]
fn test_inputs_deleted_module_in_a_read_directory_selects_its_importer_or_reports_the_path() {
    let repository = directory_repository(SMALL_FILES);
    let root = repository.path();
    add_file(
        root,
        DELETED_MODULE,
        "export const format = (value: string) => value;\n",
    );
    add_file(
        root,
        DELETED_MODULE_IMPORTER,
        "import { format } from \"./assets/data/format\";\n\nexport const shown = format(\"x\");\n",
    );
    git(root, &["rm", "--quiet", "--force", DELETED_MODULE]);

    let envelope = affected_envelope(root, DELETED_MODULE);
    let selected: BTreeSet<&str> = envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {envelope}"))
        .iter()
        .filter_map(|file| file["path"].as_str())
        .collect();
    let reported = envelope["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|error| {
            error["code"] == "CHANGED_FILE_NOT_IN_GRAPH"
                && error["file"]
                    .as_str()
                    .is_some_and(|file| file.ends_with(DELETED_MODULE))
        });
    assert!(
        selected.contains(DELETED_MODULE_IMPORTER) || reported,
        "the deleted {DELETED_MODULE} neither selects {DELETED_MODULE_IMPORTER} nor reports CHANGED_FILE_NOT_IN_GRAPH: {envelope}"
    );
}
