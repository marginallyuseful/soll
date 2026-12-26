use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const UPLOAD_TS: &str = "apps/web/src/upload.ts";
const UPLOAD_TEST_TS: &str = "apps/web/src/upload.test.ts";
const UNRELATED_TS: &str = "apps/web/src/unrelated.ts";
const PROTO_INDEX_TS: &str = "packages/proto/src/index.ts";
const FILE_PROTO: &str = "proto/acme/file/v1/file.proto";
const PROTO_PACKAGE_JSON: &str = "packages/proto/package.json";
const GENERATE_MJS: &str = "packages/proto/scripts/generate.mjs";
const FILE_OUTPUT: &str = "packages/proto/src/generated/acme/file/v1/file_pb.ts";

const SYNTHETIC_FILES: [(&str, &str); 10] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    (".gitignore", "packages/proto/src/generated/\n"),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        UPLOAD_TS,
        "import { File } from \"@acme/proto/file/v1/file\";\nexport const upload = File;\n",
    ),
    (
        UPLOAD_TEST_TS,
        "import { upload } from \"./upload\";\nexport const check = upload;\n",
    ),
    (UNRELATED_TS, "export const unrelated = 1;\n"),
    (
        "packages/proto/package.json",
        r#"{
            "name": "@acme/proto",
            "exports": {
                "./file/v1/file": {
                    "types": "./src/generated/acme/file/v1/file_pb.ts",
                    "default": "./src/generated/acme/file/v1/file_pb.js"
                },
                "./gone/v1/gone": {
                    "types": "./src/generated/acme/gone/v1/gone_pb.ts",
                    "default": "./src/generated/acme/gone/v1/gone_pb.js"
                }
            }
        }"#,
    ),
    (GENERATE_MJS, "export const generate = () => {};\n"),
    (
        FILE_PROTO,
        "syntax = \"proto3\";\npackage acme.file.v1;\nmessage File { string name = 1; }\n",
    ),
    ("proto/README.md", "Synthetic schema files.\n"),
];

const RULE: &str = r#"[plugins.generated-sources]
rules = [
  { output = "packages/proto/src/generated/{path}_pb.ts", sources = ["proto/{path}.proto", "packages/proto/scripts/generate.mjs"] },
]
"#;

const SCHEMA_ONLY_RULE: &str = r#"[plugins.generated-sources]
rules = [
  { output = "packages/proto/src/generated/{path}_pb.ts", sources = ["proto/{path}.proto"] },
]
"#;

const INVALID_RULE: &str = r#"[plugins.generated]
files = ["packages/proto/scripts/*.mjs"]

[plugins.generated-sources]
rules = [
  { output = "packages/proto/src/generated/{path}_pb.ts", sources = ["proto/{name}.proto"] },
]
"#;

const INVALID_RULE_MESSAGE: &str = "invalid [plugins.generated-sources] in soll.toml: source \
     'proto/{name}.proto': placeholder '{name}' is not in output \
     'packages/proto/src/generated/{path}_pb.ts'";

const SUBPATH_DIAGNOSTIC: &str =
    "apps/web/src/upload.ts:1:1 cannot resolve '@acme/proto/file/v1/file' from \
     'apps/web/src/upload.ts': workspace package '@acme/proto' has no source file for this \
     subpath";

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

fn synthetic_repository(extra_files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in SYNTHETIC_FILES.iter().chain(extra_files) {
        write(repository.path(), path, content);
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
    exit_code: Option<i32>,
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
        exit_code: output.status.code(),
    }
}

fn affected(repository: &Path, changed: &str) -> SollRun {
    soll(repository, &["affected", "--changed", changed])
}

#[test]
fn generated_sources_cli_without_a_rule_the_import_is_unresolved_and_the_schema_selects_nothing() {
    let repository = synthetic_repository(&[]);

    let run = affected(repository.path(), FILE_PROTO);

    assert_eq!(run.errors(), [SUBPATH_DIAGNOSTIC]);
    assert_eq!(run.files(), [FILE_PROTO]);
}

#[test]
fn generated_sources_cli_with_a_rule_the_import_resolves_without_a_diagnostic() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);

    let run = soll(repository.path(), &["inspect", UPLOAD_TS]);

    assert_eq!(run.errors(), Vec::<String>::new());
    assert_eq!(
        run.edge("@acme/proto/file/v1/file"),
        (FILE_OUTPUT, "Resolved")
    );
}

#[test]
fn generated_sources_cli_a_schema_change_selects_the_importer_and_its_test() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);

    let run = affected(repository.path(), FILE_PROTO);

    assert_eq!(run.errors(), Vec::<String>::new());
    assert_eq!(
        run.files(),
        [UPLOAD_TEST_TS, UPLOAD_TS, FILE_OUTPUT, FILE_PROTO]
    );
}

#[test]
fn generated_sources_cli_a_generator_change_selects_the_importer_and_its_test() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);

    let run = affected(repository.path(), GENERATE_MJS);

    assert_eq!(run.errors(), Vec::<String>::new());
    assert_eq!(
        run.files(),
        [
            UPLOAD_TEST_TS,
            UPLOAD_TS,
            PROTO_PACKAGE_JSON,
            GENERATE_MJS,
            FILE_OUTPUT
        ]
    );
}

#[test]
fn generated_sources_cli_selection_is_the_same_on_a_warm_cache() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);

    let cold = affected(repository.path(), FILE_PROTO);
    let warm = affected(repository.path(), FILE_PROTO);

    assert_eq!(warm.errors(), Vec::<String>::new());
    assert_eq!(warm.files(), cold.files());
    assert_eq!(
        warm.files(),
        [UPLOAD_TEST_TS, UPLOAD_TS, FILE_OUTPUT, FILE_PROTO]
    );
}

#[test]
fn generated_sources_cli_selection_is_the_same_when_the_ignored_output_is_on_disk() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);
    write(
        repository.path(),
        FILE_OUTPUT,
        "export const File = \"generated at install time\";\n",
    );

    let selection = [UPLOAD_TEST_TS, UPLOAD_TS, FILE_OUTPUT, FILE_PROTO];
    for arguments in [
        vec!["affected", "--changed", FILE_PROTO],
        vec!["affected", "--changed", FILE_PROTO, "--no-cache"],
        vec!["affected", "--changed", FILE_PROTO, "--include-untracked"],
    ] {
        let run = soll(repository.path(), &arguments);

        assert_eq!(run.errors(), Vec::<String>::new(), "{arguments:?}");
        assert_eq!(run.files(), selection, "{arguments:?}");
    }
}

#[test]
fn generated_sources_cli_a_relative_import_of_the_output_reaches_the_schema() {
    let repository = synthetic_repository(&[
        ("soll.toml", RULE),
        (
            PROTO_INDEX_TS,
            "import { File } from \"./generated/acme/file/v1/file_pb.js\";\nexport const Schema = File;\n",
        ),
    ]);

    let run = affected(repository.path(), FILE_PROTO);

    assert_eq!(run.errors(), Vec::<String>::new());
    assert_eq!(
        run.files(),
        [
            UPLOAD_TEST_TS,
            UPLOAD_TS,
            PROTO_PACKAGE_JSON,
            FILE_OUTPUT,
            PROTO_INDEX_TS,
            FILE_PROTO
        ]
    );
}

#[test]
fn generated_sources_cli_an_output_without_an_existing_source_stays_unresolved() {
    let repository = synthetic_repository(&[
        ("soll.toml", SCHEMA_ONLY_RULE),
        (
            "apps/web/src/gone.ts",
            "import { Gone } from \"@acme/proto/gone/v1/gone\";\nexport const gone = Gone;\n",
        ),
    ]);

    let run = soll(repository.path(), &["inspect", "apps/web/src/gone.ts"]);

    assert_eq!(
        run.errors(),
        [
            "apps/web/src/gone.ts:1:1 cannot resolve '@acme/proto/gone/v1/gone' from \
             'apps/web/src/gone.ts': workspace package '@acme/proto' has no source file for this \
             subpath"
        ]
    );
    assert_eq!(
        run.edge("@acme/proto/gone/v1/gone"),
        ("@acme/proto/gone/v1/gone", "Unresolved")
    );
}

#[test]
fn generated_sources_cli_an_unrelated_change_does_not_select_the_importer() {
    let repository = synthetic_repository(&[("soll.toml", RULE)]);

    let run = affected(repository.path(), UNRELATED_TS);

    assert_eq!(run.files(), [UNRELATED_TS]);
}

#[test]
fn generated_sources_cli_a_deleted_source_makes_the_import_unresolved_on_a_warm_cache() {
    let repository = synthetic_repository(&[("soll.toml", SCHEMA_ONLY_RULE)]);

    let warm = soll(repository.path(), &["inspect", UPLOAD_TS]);
    assert_eq!(warm.errors(), Vec::<String>::new());
    assert_eq!(
        warm.edge("@acme/proto/file/v1/file"),
        (FILE_OUTPUT, "Resolved")
    );

    git(repository.path(), &["rm", "--quiet", FILE_PROTO]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "delete the schema"],
    );
    let after_delete = soll(repository.path(), &["inspect", UPLOAD_TS]);

    assert_eq!(after_delete.errors(), [SUBPATH_DIAGNOSTIC]);
    assert_eq!(
        after_delete.edge("@acme/proto/file/v1/file"),
        ("@acme/proto/file/v1/file", "Unresolved")
    );
}

#[test]
fn generated_sources_cli_an_invalid_rule_is_an_error_in_the_envelope() {
    let repository = synthetic_repository(&[("soll.toml", INVALID_RULE)]);

    for (arguments, code) in [
        (vec!["affected", "--changed", FILE_PROTO], "HARD_FAILURE"),
        (vec!["inspect", UPLOAD_TS], "INVALID_CONFIG"),
        (vec!["check", "generated"], "INVALID_CONFIG"),
        (vec!["config", "generated"], "INVALID_CONFIG"),
    ] {
        let run = soll(repository.path(), &arguments);

        assert_eq!(run.envelope["ok"], false, "{arguments:?}");
        assert_eq!(run.exit_code, Some(1), "{arguments:?}");
        let errors: Vec<(&str, &str)> = run.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| Some((error["code"].as_str()?, error["message"].as_str()?)))
            .collect();
        assert_eq!(errors, [(code, INVALID_RULE_MESSAGE)], "{arguments:?}");
    }
}
