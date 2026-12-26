use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const SRC: &str = "apps/web/src";
const REGEX_FORMS: [(&str, &str); 5] = [
    ("quote_class", r#"const re = /["'`]/;"#),
    ("backtick", "const re = /`/g;"),
    (
        "double_quote",
        r#"function strip(s: string) { return s.replace(/"/g, ''); }"#,
    ),
    ("single_quote", "const list = [/'/, 1];"),
    ("template", r#"const text = `${"a".replace(/`/g, "")}`;"#),
];
const MODULE_EXTENSIONS: [&str; 4] = ["mjs", "cjs", "mts", "cts"];
const QUERY_TS: &str = "apps/web/src/query.ts";
const PACKAGES_TS: &str = "apps/web/src/packages.ts";
const STATIC_FILES: [(&str, &str); 14] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    ("apps/web/src/base.ts", "export const base = 1;"),
    ("apps/web/src/late.ts", "export const late = 1;"),
    ("apps/web/src/style.css", "body {}"),
    ("apps/web/src/job.ts", "export {};"),
    (
        QUERY_TS,
        "import url from './style.css?url';\n\
         import raw from './base.ts?raw';\n\
         import Job from './job?worker';\n\
         import inline from './style.css?inline';\n\
         import missing from './missing.css?raw';\n",
    ),
    (
        PACKAGES_TS,
        "import { single } from '@acme/single';\n\
         import data from '@acme/data/data.json';\n\
         import gone from '@acme/data/gone.json';\n",
    ),
    (
        "packages/single/package.json",
        r#"{ "name": "@acme/single", "exports": "./src/main.ts" }"#,
    ),
    ("packages/single/src/main.ts", "export const single = 1;"),
    (
        "packages/data/package.json",
        r#"{
            "name": "@acme/data",
            "exports": { "./data.json": "./data.json", "./gone.json": "./gone.json" }
        }"#,
    ),
    ("packages/data/data.json", "{}"),
    ("apps/web/src/plain.ts", "import { base } from './base';\n"),
    ("apps/web/src/unused.ts", "export const unused = 1;"),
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
    synthetic_repository_with(&[])
}

fn synthetic_repository_with(extra_files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut files: Vec<(String, String)> = STATIC_FILES
        .iter()
        .chain(extra_files)
        .map(|(path, content)| (path.to_string(), content.to_string()))
        .collect();
    for (name, statement) in REGEX_FORMS {
        files.push((
            format!("{SRC}/regex_{name}.ts"),
            format!(
                "import {{ base }} from './base';\n{statement}\nimport {{ late }} from './late';\n"
            ),
        ));
    }
    for extension in MODULE_EXTENSIONS {
        files.push((
            format!("{SRC}/module_{extension}.{extension}"),
            "import { base } from './base';\n".to_string(),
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

const REAL_UNRESOLVED_IMPORTS: [&str; 2] = [
    "apps/web/src/packages.ts:3:1 cannot resolve '@acme/data/gone.json' from \
     'apps/web/src/packages.ts': workspace package '@acme/data' has no source file for this \
     subpath",
    "apps/web/src/query.ts:5:1 cannot resolve './missing.css?raw' from 'apps/web/src/query.ts': \
     no discovered source file matches the relative path",
];

#[test]
fn parser_resolver_gaps_cli_import_after_a_regex_literal_is_affected() {
    let repository = synthetic_repository();

    let run = soll(
        repository.path(),
        &["affected", "--changed", "apps/web/src/late.ts"],
    );

    assert_eq!(
        run.files(),
        [
            "apps/web/src/late.ts",
            "apps/web/src/regex_backtick.ts",
            "apps/web/src/regex_double_quote.ts",
            "apps/web/src/regex_quote_class.ts",
            "apps/web/src/regex_single_quote.ts",
            "apps/web/src/regex_template.ts",
        ]
    );
}

#[test]
fn parser_resolver_gaps_cli_module_extension_files_are_affected_by_their_imports() {
    let repository = synthetic_repository();

    let run = soll(
        repository.path(),
        &[
            "affected",
            "--changed",
            "apps/web/src/unused.ts",
            "apps/web/src/base.ts",
        ],
    );

    let affected = run.files();
    for extension in MODULE_EXTENSIONS {
        let module = format!("{SRC}/module_{extension}.{extension}");
        assert!(
            affected.contains(&module.as_str()),
            "{module} in {affected:?}"
        );
    }
    assert!(affected.contains(&"apps/web/src/plain.ts"), "{affected:?}");
    assert!(!affected.contains(&"apps/web/src/job.ts"), "{affected:?}");
}

#[test]
fn parser_resolver_gaps_cli_vite_query_import_keeps_the_edge_to_the_file() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", QUERY_TS]);

    assert_eq!(
        run.edge("./style.css?url"),
        ("apps/web/src/style.css", "Resolved")
    );
    assert_eq!(
        run.edge("./base.ts?raw"),
        ("apps/web/src/base.ts", "Resolved")
    );
    assert_eq!(
        run.edge("./job?worker"),
        ("apps/web/src/job.ts", "Resolved")
    );
    assert_eq!(
        run.edge("./style.css?inline"),
        ("apps/web/src/style.css", "Resolved")
    );
    assert_eq!(
        run.edge("./missing.css?raw"),
        ("./missing.css?raw", "Unresolved")
    );
}

#[test]
fn parser_resolver_gaps_cli_vite_query_target_change_reaches_the_importer() {
    let repository = synthetic_repository();

    let run = soll(
        repository.path(),
        &["affected", "--changed", "apps/web/src/style.css"],
    );

    assert!(run.files().contains(&QUERY_TS), "{:?}", run.files());
}

#[test]
fn parser_resolver_gaps_cli_exports_targets_resolve_to_existing_files() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", PACKAGES_TS]);

    assert_eq!(
        run.edge("@acme/single"),
        ("packages/single/src/main.ts", "Resolved")
    );
    assert_eq!(
        run.edge("@acme/data/data.json"),
        ("packages/data/data.json", "Resolved")
    );
    assert_eq!(
        run.edge("@acme/data/gone.json"),
        ("@acme/data/gone.json", "Unresolved")
    );
}

const BUILT_TS: &str = "apps/web/src/built.ts";
const BUILD_OUTPUT_FILES: [(&str, &str); 3] = [
    (".gitignore", "packages/built/dist/\n"),
    (
        "packages/built/package.json",
        r#"{ "name": "@acme/built", "exports": { "./sub": "./dist/sub.js" } }"#,
    ),
    (BUILT_TS, "import { sub } from '@acme/built/sub';\n"),
];

#[test]
fn parser_resolver_gaps_cli_exports_target_in_ignored_build_output_resolves_as_on_a_clean_checkout()
{
    let repository = synthetic_repository_with(&BUILD_OUTPUT_FILES);
    let inspect = ["inspect", BUILT_TS, "--no-cache"];

    let clean = soll(repository.path(), &inspect);
    let build_output = repository.path().join("packages/built/dist");
    std::fs::create_dir_all(&build_output).expect("a build directory");
    std::fs::write(build_output.join("sub.js"), "export const sub = 1;\n").expect("build output");
    let built = soll(repository.path(), &inspect);

    assert_eq!(
        clean.edge("@acme/built/sub"),
        ("@acme/built/sub", "Unresolved")
    );
    assert_eq!(built.edge("@acme/built/sub"), clean.edge("@acme/built/sub"));
    assert_eq!(built.errors(), clean.errors());
}

const TYPED_TS: &str = "apps/web/src/typed.ts";
const TYPED_INDEX_TS: &str = "packages/typed/src/index.ts";
const DECLARATION_OUTPUT_FILES: [(&str, &str); 5] = [
    (".gitignore", "packages/typed/dist/\n"),
    (
        "packages/typed/package.json",
        r#"{
            "name": "@acme/typed",
            "main": "dist/index.js",
            "types": "dist/index.d.ts",
            "exports": {
                ".": { "types": "./dist/index.d.ts", "default": "./dist/index.js" },
                "./sub": "./dist/sub.js"
            }
        }"#,
    ),
    (TYPED_INDEX_TS, "export const typed = 1;\n"),
    ("packages/typed/src/sub.ts", "export const sub = 1;\n"),
    (
        TYPED_TS,
        "import { typed } from '@acme/typed';\nimport { sub } from '@acme/typed/sub';\n",
    ),
];
const DECLARATION_OUTPUT: [(&str, &str); 4] = [
    ("index.js", "export const typed = 1;\n"),
    ("index.d.ts", "export declare const typed: number;\n"),
    ("sub.js", "export const sub = 1;\n"),
    ("sub.d.ts", "export declare const sub: number;\n"),
];

fn write_declaration_output(repository: &Path) {
    let build_output = repository.join("packages/typed/dist");
    std::fs::create_dir_all(&build_output).expect("a build directory");
    for (name, content) in DECLARATION_OUTPUT {
        std::fs::write(build_output.join(name), content).expect("build output");
    }
}

fn assert_resolves_as_on_a_clean_checkout(clean: &SollRun, built: &SollRun) {
    assert_eq!(clean.edge("@acme/typed"), (TYPED_INDEX_TS, "Resolved"));
    assert_eq!(
        clean.edge("@acme/typed/sub"),
        ("packages/typed/src/sub.ts", "Resolved")
    );
    assert_eq!(built.edge("@acme/typed"), clean.edge("@acme/typed"));
    assert_eq!(built.edge("@acme/typed/sub"), clean.edge("@acme/typed/sub"));
    assert_eq!(built.errors(), clean.errors());
}

#[test]
fn parser_resolver_gaps_cli_ignored_declaration_output_resolves_as_on_a_clean_checkout() {
    let repository = synthetic_repository_with(&DECLARATION_OUTPUT_FILES);
    let inspect = ["inspect", TYPED_TS, "--no-cache"];

    let clean = soll(repository.path(), &inspect);
    write_declaration_output(repository.path());
    let built = soll(repository.path(), &inspect);

    assert_resolves_as_on_a_clean_checkout(&clean, &built);
}

#[test]
fn parser_resolver_gaps_cli_ignored_declaration_output_resolves_as_on_a_clean_checkout_with_the_cache(
) {
    let clean_checkout = synthetic_repository_with(&DECLARATION_OUTPUT_FILES);
    let built_checkout = synthetic_repository_with(&DECLARATION_OUTPUT_FILES);
    write_declaration_output(built_checkout.path());
    let inspect = ["inspect", TYPED_TS];

    let clean = soll(clean_checkout.path(), &inspect);
    let built = soll(built_checkout.path(), &inspect);

    assert_resolves_as_on_a_clean_checkout(&clean, &built);
}

#[test]
fn parser_resolver_gaps_cli_only_real_unresolved_imports_get_a_diagnostic() {
    let repository = synthetic_repository();
    let changed = ["affected", "--changed", QUERY_TS, PACKAGES_TS];

    let cold = soll(repository.path(), &changed);
    let warm = soll(repository.path(), &changed);

    assert_eq!(cold.errors(), REAL_UNRESOLVED_IMPORTS);
    assert_eq!(warm.errors(), REAL_UNRESOLVED_IMPORTS);
}

const LOST_TS: &str = "apps/web/src/lost.ts";
const LOST_SOURCE: &str =
    "import { base } from './base';\nif (base) /`/.test(String(base));\nimport { late } from './late';\n";
const LOST_REPORT: [&str; 1] = [
    "apps/web/src/lost.ts:3:1 the import scanner did not read 1 module statement ('./late'); \
      the full parser recovered it",
];

#[test]
fn parser_resolver_gaps_cli_import_lost_by_the_scanner_is_recovered_and_reported() {
    let repository = synthetic_repository_with(&[(LOST_TS, LOST_SOURCE)]);
    let changed = ["affected", "--changed", "apps/web/src/late.ts"];

    let cold = soll(repository.path(), &changed);
    let warm = soll(repository.path(), &changed);

    for run in [cold, warm] {
        let reports: Vec<String> = run
            .errors()
            .into_iter()
            .filter(|error| error.starts_with(LOST_TS))
            .collect();
        assert!(run.files().contains(&LOST_TS), "{:?}", run.files());
        assert_eq!(reports, LOST_REPORT);
    }
}

const HASHBANG_TS: &str = "apps/web/src/script.ts";
const HASHBANG_SOURCE: &str = "#!/usr/bin/env node\nimport { base } from './base';\n\
     import { gone } from './gone';\nexport { other } from './other';\n";
const HASHBANG_REPORTS: [&str; 2] = [
    "apps/web/src/script.ts:3:1 cannot resolve './gone' from 'apps/web/src/script.ts': \
     no discovered source file matches the relative path",
    "apps/web/src/script.ts:4:1 cannot resolve './other' from 'apps/web/src/script.ts': \
     no discovered source file matches the relative path",
];

#[test]
fn parser_resolver_gaps_cli_unresolved_import_in_a_source_with_a_hashbang_has_its_own_line() {
    let repository = synthetic_repository_with(&[(HASHBANG_TS, HASHBANG_SOURCE)]);

    let run = soll(repository.path(), &["inspect", HASHBANG_TS]);

    let reports: Vec<String> = run
        .errors()
        .into_iter()
        .filter(|error| error.starts_with(HASHBANG_TS))
        .collect();
    assert_eq!(reports, HASHBANG_REPORTS);
}

const ASSETS_TS: &str = "apps/web/src/assets.ts";
const THEME_CSS: &str = "packages/assets/theme.css";
const ASSET_FILES: [(&str, &str); 3] = [
    (
        "packages/assets/package.json",
        r#"{ "name": "@acme/assets" }"#,
    ),
    (THEME_CSS, "body {}\n"),
    (
        ASSETS_TS,
        "import '@acme/assets/theme.css';\nimport '@acme/assets/missing.css';\n",
    ),
];

#[test]
fn parser_resolver_gaps_cli_plain_subpath_to_a_tracked_asset_is_unresolved_and_selects_the_importer(
) {
    let repository = synthetic_repository_with(&ASSET_FILES);

    let inspected = soll(repository.path(), &["inspect", ASSETS_TS]);
    let affected = soll(repository.path(), &["affected", "--changed", THEME_CSS]);

    assert_eq!(
        inspected.edge("@acme/assets/theme.css"),
        ("@acme/assets/theme.css", "Unresolved")
    );
    assert_eq!(
        inspected.edge("@acme/assets/missing.css"),
        ("@acme/assets/missing.css", "Unresolved")
    );
    assert_eq!(
        affected.files(),
        [ASSETS_TS, "packages/assets/package.json", THEME_CSS]
    );
}
