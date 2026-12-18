use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const VITEST_CONFIG: &str = r#"import { defineConfig } from "vitest/config";

export default defineConfig({
  resolve: {
    alias: {
      "@lib": "lib",
      "@src": "src",
    },
  },
  test: {
    include: ["src/**/*.test.ts"],
    setupFiles: ["./setup/mocks.ts"],
  },
});
"#;

const SETUP_SOURCE: &str = r#"import { vi } from "vitest";
import { value } from "../src/targets/setup-mocked";

vi.mock("../src/targets/setup-mocked", () => ({ value: vi.fn() }));

export const setupValue = value;
"#;

const TARGET_SOURCE: &str = "export const value = 1;\n";

const OPTION_OFF: &str = "[analysis]\nvitest-factory-mock-exclusion = false\n";

struct Case {
    test: &'static str,
    source: &'static str,
}

const EXCLUDED: Case = Case {
    test: "src/excluded.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/excluded";

vi.mock("./targets/excluded", () => ({ value: vi.fn() }));

it("uses the mock", () => {
  expect(value).toBeDefined();
});
"#,
};

const EXCLUDED_FUNCTION: Case = Case {
    test: "src/excluded-function.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/excluded-function";

vi.mock("./targets/excluded-function", function () {
  return { value: 2 };
});

it("uses the mock", async () => {
  const again = await import("./targets/excluded-function");
  expect([value, again]).toBeDefined();
});
"#,
};

const EXCLUDED_ALIAS: Case = Case {
    test: "src/excluded-alias.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/excluded-alias";

vi.mock("@src/targets/excluded-alias", () => ({ value: 2 }));

it("uses the mock", () => {
  expect(value).toBe(2);
});
"#,
};

const EXCLUDED_DO_MOCK: Case = Case {
    test: "src/excluded-do-mock.test.ts",
    source: r#"import { expect, it, vi } from "vitest";

it("uses the mock", async () => {
  vi.doMock("./targets/excluded-do-mock", () => ({ value: 2 }));
  const { value } = await import("./targets/excluded-do-mock");
  expect(value).toBe(2);
});
"#,
};

const INDIRECT: Case = Case {
    test: "src/indirect.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/indirect";
import { user } from "./targets/indirect-user";

vi.mock("./targets/indirect", () => ({ value: vi.fn() }));

it("uses the mock", () => {
  expect([value, user]).toBeDefined();
});
"#,
};

const INDIRECT_USER_SOURCE: &str =
    "import { value } from \"./indirect\";\n\nexport const user = value;\n";

const KEEP_AUTOMOCK: Case = Case {
    test: "src/keep-automock.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-automock";

vi.mock("./targets/keep-automock");

it("uses the automock", () => {
  expect(value).toBeUndefined();
});
"#,
};

const KEEP_IMPORT_ORIGINAL: Case = Case {
    test: "src/keep-import-original.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-import-original";

vi.mock("./targets/keep-import-original", async (importOriginal) => ({
  ...(await importOriginal()),
}));

it("uses the original", () => {
  expect(value).toBe(1);
});
"#,
};

const KEEP_IMPORT_ACTUAL: Case = Case {
    test: "src/keep-import-actual.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-import-actual";

vi.mock("./targets/keep-import-actual", async () => ({
  ...(await vi.importActual("./targets/keep-import-actual")),
}));

it("uses the original", () => {
  expect(value).toBe(1);
});
"#,
};

const KEEP_UNMOCK: Case = Case {
    test: "src/keep-unmock.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-unmock";

vi.mock("./targets/keep-unmock", () => ({ value: 2 }));
vi.unmock("./targets/keep-unmock");

it("uses the original", () => {
  expect(value).toBe(1);
});
"#,
};

const KEEP_IMPORT_EXPRESSION: Case = Case {
    test: "src/keep-import-expression.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-import-expression";

vi.mock(import("./targets/keep-import-expression"), () => ({ value: 2 }));

it("uses the mock", () => {
  expect(value).toBe(2);
});
"#,
};

const KEEP_ALIAS: Case = Case {
    test: "src/keep-alias.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-alias";

vi.mock("@lib/targets/keep-alias", () => ({ value: 2 }));

it("uses the original", () => {
  expect(value).toBe(1);
});
"#,
};

const KEEP_DO_MOCK_AFTER_STATIC: Case = Case {
    test: "src/keep-do-mock-after-static.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-do-mock-after-static";

it("uses the original", () => {
  vi.doMock("./targets/keep-do-mock-after-static", () => ({ value: 2 }));
  expect(value).toBe(1);
});
"#,
};

const KEEP_DO_MOCK_AFTER_IMPORT: Case = Case {
    test: "src/keep-do-mock-after-import.test.ts",
    source: r#"import { expect, it, vi } from "vitest";

it("uses the original", async () => {
  const { value } = await import("./targets/keep-do-mock-after-import");
  vi.doMock("./targets/keep-do-mock-after-import", () => ({ value: 2 }));
  expect(value).toBe(1);
});
"#,
};

const KEEP_NESTED_MOCK: Case = Case {
    test: "src/keep-nested-mock.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/keep-nested-mock";

it("uses the mock", () => {
  vi.mock("./targets/keep-nested-mock", () => ({ value: 2 }));
  expect(value).toBe(2);
});
"#,
};

const MANUAL_MOCK: Case = Case {
    test: "src/manual-mock.test.ts",
    source: r#"import { expect, it, vi } from "vitest";
import { value } from "./targets/manual-mock";

vi.mock("./targets/manual-mock");

it("uses the manual mock", () => {
  expect(value).toBe(3);
});
"#,
};

const CASES: [&Case; 15] = [
    &EXCLUDED,
    &EXCLUDED_FUNCTION,
    &EXCLUDED_ALIAS,
    &EXCLUDED_DO_MOCK,
    &INDIRECT,
    &KEEP_AUTOMOCK,
    &KEEP_IMPORT_ORIGINAL,
    &KEEP_IMPORT_ACTUAL,
    &KEEP_UNMOCK,
    &KEEP_IMPORT_EXPRESSION,
    &KEEP_ALIAS,
    &KEEP_DO_MOCK_AFTER_STATIC,
    &KEEP_DO_MOCK_AFTER_IMPORT,
    &KEEP_NESTED_MOCK,
    &MANUAL_MOCK,
];

const KEEP_CASES: [&Case; 9] = [
    &KEEP_AUTOMOCK,
    &KEEP_IMPORT_ORIGINAL,
    &KEEP_IMPORT_ACTUAL,
    &KEEP_UNMOCK,
    &KEEP_IMPORT_EXPRESSION,
    &KEEP_ALIAS,
    &KEEP_DO_MOCK_AFTER_STATIC,
    &KEEP_DO_MOCK_AFTER_IMPORT,
    &KEEP_NESTED_MOCK,
];

const EXCLUDED_CASES: [&Case; 4] = [
    &EXCLUDED,
    &EXCLUDED_FUNCTION,
    &EXCLUDED_ALIAS,
    &EXCLUDED_DO_MOCK,
];

fn target_of(case: &Case) -> String {
    let name = case
        .test
        .trim_start_matches("src/")
        .trim_end_matches(".test.ts");
    format!("src/targets/{name}.ts")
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

fn synthetic_repository(soll_toml: Option<&str>) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut files = vec![
        (
            "package.json".to_string(),
            r#"{ "name": "acme-app", "private": true }"#.to_string(),
        ),
        ("vitest.config.ts".to_string(), VITEST_CONFIG.to_string()),
        ("setup/mocks.ts".to_string(), SETUP_SOURCE.to_string()),
        (
            "src/targets/setup-mocked.ts".to_string(),
            TARGET_SOURCE.to_string(),
        ),
        (
            "src/targets/indirect-user.ts".to_string(),
            INDIRECT_USER_SOURCE.to_string(),
        ),
        (
            "lib/targets/keep-alias.ts".to_string(),
            TARGET_SOURCE.to_string(),
        ),
        (
            "src/targets/__mocks__/manual-mock.ts".to_string(),
            "export const value = 3;\n".to_string(),
        ),
    ];
    for case in CASES {
        files.push((case.test.to_string(), case.source.to_string()));
        files.push((target_of(case), TARGET_SOURCE.to_string()));
    }
    if let Some(content) = soll_toml {
        files.push(("soll.toml".to_string(), content.to_string()));
    }
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn soll(repository: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selected(repository: &Path, changed: &str) -> Vec<String> {
    let envelope = soll(repository, &["affected", "--changed", changed]);
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the data has files: {envelope}"))
        .iter()
        .filter_map(|entry| entry["path"].as_str())
        .map(str::to_string)
        .collect();
    paths.sort_unstable();
    paths
}

fn direct_edge_targets(repository: &Path, from: &str) -> Vec<String> {
    let envelope = soll(repository, &["inspect", from]);
    let mut targets: Vec<String> = envelope["data"]["edges"]
        .as_array()
        .unwrap_or_else(|| panic!("the data has edges: {envelope}"))
        .iter()
        .filter(|edge| edge["from"] == from && edge["kind"] != "Unresolved")
        .filter_map(|edge| edge["to"].as_str())
        .map(str::to_string)
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets
}

fn tests_selected_by_their_target(repository: &Path, cases: &[&Case]) -> Vec<&'static str> {
    cases
        .iter()
        .filter(|case| selected(repository, &target_of(case)).contains(&case.test.to_string()))
        .map(|case| case.test)
        .collect()
}

#[test]
fn vitest_factory_mock_exclusion_cli_parameterless_factory_does_not_select_the_test() {
    let repository = synthetic_repository(None);

    assert_eq!(
        tests_selected_by_their_target(repository.path(), &EXCLUDED_CASES),
        Vec::<&str>::new()
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_inspect_shows_no_direct_edge_to_the_mocked_module() {
    let repository = synthetic_repository(None);

    let with_direct_edge: Vec<&str> = EXCLUDED_CASES
        .iter()
        .filter(|case| direct_edge_targets(repository.path(), case.test).contains(&target_of(case)))
        .map(|case| case.test)
        .collect();

    assert_eq!(with_direct_edge, Vec::<&str>::new());
}

#[test]
fn vitest_factory_mock_exclusion_cli_path_through_another_module_selects_the_test() {
    let repository = synthetic_repository(None);

    let edges = direct_edge_targets(repository.path(), INDIRECT.test);

    assert!(
        !edges.contains(&"src/targets/indirect.ts".to_string()),
        "the direct edge is removed: {edges:?}"
    );
    assert!(
        edges.contains(&"src/targets/indirect-user.ts".to_string()),
        "the edge to the other module stays: {edges:?}"
    );
    assert!(
        selected(repository.path(), "src/targets/indirect.ts").contains(&INDIRECT.test.to_string())
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_each_keep_case_selects_the_test() {
    let repository = synthetic_repository(None);

    let all: Vec<&str> = KEEP_CASES.iter().map(|case| case.test).collect();

    assert_eq!(
        tests_selected_by_their_target(repository.path(), &KEEP_CASES),
        all
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_alias_to_a_different_file_keeps_both_edges() {
    let repository = synthetic_repository(None);

    let edges = direct_edge_targets(repository.path(), KEEP_ALIAS.test);

    assert!(
        edges.contains(&"src/targets/keep-alias.ts".to_string()),
        "the import edge stays: {edges:?}"
    );
    assert!(
        edges.contains(&"lib/targets/keep-alias.ts".to_string()),
        "the mock edge stays: {edges:?}"
    );
    assert!(selected(repository.path(), "lib/targets/keep-alias.ts")
        .contains(&KEEP_ALIAS.test.to_string()));
}

#[test]
fn vitest_factory_mock_exclusion_cli_mock_in_a_setup_file_selects_the_tests() {
    let repository = synthetic_repository(None);

    let edges = direct_edge_targets(repository.path(), "setup/mocks.ts");
    let files = selected(repository.path(), "src/targets/setup-mocked.ts");

    assert!(
        edges.contains(&"src/targets/setup-mocked.ts".to_string()),
        "the setup file keeps the edge: {edges:?}"
    );
    assert!(
        files.contains(&EXCLUDED.test.to_string()),
        "a test of the config is selected: {files:?}"
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_manual_mock_file_selects_the_automock_test() {
    let repository = synthetic_repository(None);

    let files = selected(repository.path(), "src/targets/__mocks__/manual-mock.ts");
    let by_module = selected(repository.path(), "src/targets/manual-mock.ts");

    assert!(
        files.contains(&MANUAL_MOCK.test.to_string()),
        "the __mocks__ file selects the test: {files:?}"
    );
    assert!(
        by_module.contains(&MANUAL_MOCK.test.to_string()),
        "the module selects the test: {by_module:?}"
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_explain_shows_the_removed_edge_and_its_reason() {
    let repository = synthetic_repository(None);

    let envelope = soll(
        repository.path(),
        &[
            "affected",
            "--changed",
            "src/targets/excluded.ts",
            "--explain",
        ],
    );

    assert_eq!(
        envelope["data"]["excludedEdges"],
        serde_json::json!([{
            "from": "src/excluded.test.ts",
            "to": "src/targets/excluded.ts",
            "specifier": "./targets/excluded",
            "reason": "vitest-factory-mock",
        }]),
        "envelope: {envelope}"
    );
}

#[test]
fn vitest_factory_mock_exclusion_cli_option_off_keeps_each_edge() {
    let repository = synthetic_repository(Some(OPTION_OFF));

    let all: Vec<&str> = EXCLUDED_CASES.iter().map(|case| case.test).collect();
    let manual_mock = selected(repository.path(), "src/targets/__mocks__/manual-mock.ts");

    assert_eq!(
        tests_selected_by_their_target(repository.path(), &EXCLUDED_CASES),
        all
    );
    assert_eq!(
        direct_edge_targets(repository.path(), INDIRECT.test),
        [
            "src/targets/indirect-user.ts",
            "src/targets/indirect.ts",
            "vitest.config.ts"
        ]
    );
    assert_eq!(manual_mock, ["src/targets/__mocks__/manual-mock.ts"]);
}
