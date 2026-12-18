use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const POSITIONS_TSX: &str = "src/positions.tsx";
const WIDGET_TEST_TS: &str = "src/widget.test.ts";
const NON_LITERAL_TS: &str = "src/non-literal.test.ts";

const POSITIONS_SOURCE: &str = r#"import { lazy } from "react";

export const Lazy = lazy(() => import("./targets/lazy"));

export async function loadAll() {
  const [first] = await Promise.all([import("./targets/promise-all")]);
  const { named } = await import("./targets/destructured");
  return [first, named];
}

export function loadThen() {
  return import("./targets/then-chain").then((module) => module.default);
}

export default class Registry {
  loader = () => import("./targets/class-property");

  static {
    import("./targets/static-block");
  }

  async load() {
    return import("./targets/class-method");
  }
}

export const view = <Route load={() => import("./targets/jsx-attribute")} />;

export const template = () => import(`./targets/template-literal`);
"#;

const POSITION_TARGETS: [&str; 9] = [
    "lazy",
    "promise-all",
    "destructured",
    "then-chain",
    "class-property",
    "static-block",
    "class-method",
    "jsx-attribute",
    "template-literal",
];

const WIDGET_TEST_SOURCE: &str = r#"import { describe, expect, it, vi } from "vitest";

vi.mock("./mocks/with-factory", () => ({ value: vi.fn() }));
vi.unmock("./mocks/unmocked");

describe("widget", () => {
  it("loads", async () => {
    vi.doMock("./mocks/do-mock", () => ({ value: 1 }));
    const actual = await vi.importActual("./mocks/import-actual");
    const mocked = await vi.importMock("./mocks/import-mock");
    const { value } = await import("./mocks/with-factory");
    expect([actual, mocked, value]).toBeDefined();
  });
});
"#;

const MOCK_TARGETS: [&str; 5] = [
    "with-factory",
    "unmocked",
    "do-mock",
    "import-actual",
    "import-mock",
];

const FACTORY_MOCK_TARGETS: [&str; 2] = ["src/mocks/with-factory.ts", "src/mocks/do-mock.ts"];

const NON_LITERAL_SOURCE: &str = r#"import { vi } from "vitest";

export const load = (name: string) => import(name);
export const loadLocale = (name: string) => import(`./locales/${name}`);
vi.mock(globalThis.target, () => ({}));
"#;

const NON_LITERAL_ERRORS: [&str; 3] = [
    "src/non-literal.test.ts:3:39 cannot resolve 'import(name)' from \
     'src/non-literal.test.ts': the specifier is not a string literal",
    "src/non-literal.test.ts:4:45 cannot resolve 'import(`./locales/${name}`)' from \
     'src/non-literal.test.ts': the specifier is not a string literal",
    "src/non-literal.test.ts:5:1 cannot resolve 'vi.mock(globalThis.target)' from \
     'src/non-literal.test.ts': the specifier is not a string literal",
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

fn synthetic_repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut files = vec![
        (
            "package.json".to_string(),
            r#"{ "name": "acme-app", "private": true }"#.to_string(),
        ),
        (POSITIONS_TSX.to_string(), POSITIONS_SOURCE.to_string()),
        (WIDGET_TEST_TS.to_string(), WIDGET_TEST_SOURCE.to_string()),
        (NON_LITERAL_TS.to_string(), NON_LITERAL_SOURCE.to_string()),
    ];
    for target in POSITION_TARGETS {
        files.push((
            format!("src/targets/{target}.ts"),
            "export default 1;\nexport const named = 2;\n".to_string(),
        ));
    }
    for target in MOCK_TARGETS {
        files.push((
            format!("src/mocks/{target}.ts"),
            "export const value = 1;\n".to_string(),
        ));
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

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn errors(&self) -> Vec<String> {
        let mut errors: Vec<String> = self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .map(|error| {
                format!(
                    "{}:{}:{} {}",
                    error["file"].as_str().unwrap_or("-"),
                    error["line"],
                    error["column"],
                    error["message"].as_str().unwrap_or("-")
                )
            })
            .collect();
        errors.sort_unstable();
        errors
    }

    fn paths(&self, list: &str) -> Vec<&str> {
        self.envelope["data"][list]
            .as_array()
            .expect("the data has the list")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect()
    }

    fn edge_targets(&self, from: &str) -> Vec<&str> {
        let mut targets: Vec<&str> = self.envelope["data"]["edges"]
            .as_array()
            .expect("the data has edges")
            .iter()
            .filter(|edge| edge["from"] == from && edge["kind"] != "Unresolved")
            .filter_map(|edge| edge["to"].as_str())
            .collect();
        targets.sort_unstable();
        targets.dedup();
        targets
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
        exit_code: output.status.code(),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn missing_edges(run: &SollRun, from: &str, directory: &str, targets: &[&str]) -> Vec<String> {
    let edges = run.edge_targets(from);
    targets
        .iter()
        .map(|target| format!("src/{directory}/{target}.ts"))
        .filter(|path| !edges.contains(&path.as_str()))
        .collect()
}

fn unselected_targets(
    repository: &Path,
    importer: &str,
    directory: &str,
    targets: &[&str],
) -> Vec<String> {
    targets
        .iter()
        .map(|target| format!("src/{directory}/{target}.ts"))
        .filter(|path| {
            let run = soll(repository, &["affected", "--changed", path]);
            !run.paths("files").contains(&importer)
        })
        .collect()
}

#[test]
fn literal_dynamic_import_cli_inspect_shows_an_edge_for_each_position() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", POSITIONS_TSX]);

    assert_eq!(
        missing_edges(&run, POSITIONS_TSX, "targets", &POSITION_TARGETS),
        Vec::<String>::new()
    );
}

#[test]
fn literal_dynamic_import_cli_affected_selects_the_importer_for_each_position() {
    let repository = synthetic_repository();

    assert_eq!(
        unselected_targets(
            repository.path(),
            POSITIONS_TSX,
            "targets",
            &POSITION_TARGETS
        ),
        Vec::<String>::new()
    );
}

#[test]
fn literal_dynamic_import_cli_inspect_shows_an_edge_for_each_vitest_mock_target_that_loads_the_module(
) {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", WIDGET_TEST_TS]);

    assert_eq!(
        missing_edges(&run, WIDGET_TEST_TS, "mocks", &MOCK_TARGETS),
        FACTORY_MOCK_TARGETS
    );
}

#[test]
fn literal_dynamic_import_cli_affected_selects_the_test_for_each_vitest_mock_target_that_loads_the_module(
) {
    let repository = synthetic_repository();

    assert_eq!(
        unselected_targets(repository.path(), WIDGET_TEST_TS, "mocks", &MOCK_TARGETS),
        FACTORY_MOCK_TARGETS
    );
}

#[test]
fn literal_dynamic_import_cli_non_literal_specifiers_give_diagnostics_cold_and_warm() {
    let repository = synthetic_repository();
    let strict = ["affected", "--changed", NON_LITERAL_TS, "--strict"];

    let cold = soll(repository.path(), &strict);
    let warm = soll(repository.path(), &strict);

    assert_eq!(cold.errors(), NON_LITERAL_ERRORS);
    assert_eq!(cold.exit_code, Some(1));
    assert_eq!(warm.errors(), NON_LITERAL_ERRORS);
    assert_eq!(warm.exit_code, Some(1));
}

#[test]
fn literal_dynamic_import_cli_inspect_reports_non_literal_specifiers() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", NON_LITERAL_TS]);

    assert_eq!(run.errors(), NON_LITERAL_ERRORS);
}
