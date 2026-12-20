use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde_json::Value;
use soll_cli::generated_setup::GeneratedSetup;
use soll_cli::graph_builder::build_graph_for_diagnose;
use soll_core::config::SollConfig;
use soll_core::vfs::{OsFs, Vfs};
use soll_plugin::registry::PluginRegistry;
use tempfile::TempDir;

const USER_PROTO: &str = "proto/acme/v1/user.proto";
const USER_PAGE: &str = "apps/web/src/user-page.ts";
const ORDER_PAGE: &str = "apps/web/src/order-page.ts";
const GENERATE_MJS: &str = "packages/proto/scripts/generate.mjs";
const HEADER_COMMENT: &str = "# soll.toml";
const UNRESOLVED_MARK: &str = "cannot resolve";

const PROTO_PACKAGE_FILES: [(&str, &str); 10] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    ("packages/proto/.gitignore", "src/generated/\n"),
    (
        "packages/proto/package.json",
        r#"{
            "name": "@acme/proto",
            "scripts": { "generate": "node scripts/generate.mjs" },
            "exports": {
                "./*": {
                    "types": "./src/generated/*_pb.d.ts",
                    "default": "./src/generated/*_pb.js"
                }
            }
        }"#,
    ),
    (GENERATE_MJS, "export const generate = () => {};\n"),
    (
        USER_PROTO,
        "syntax = \"proto3\";\npackage acme.v1;\nmessage User { string name = 1; }\n",
    ),
    (
        "proto/acme/v1/order.proto",
        "syntax = \"proto3\";\npackage acme.v1;\nmessage Order { string id = 1; }\n",
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        USER_PAGE,
        "import { User } from \"@acme/proto/acme/v1/user\";\nexport const page = User;\n",
    ),
    (
        ORDER_PAGE,
        "import { Order } from \"@acme/proto/acme/v1/order\";\nexport const page = Order;\n",
    ),
    ("apps/web/src/other.ts", "export const other = 1;\n"),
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

fn write(repository: &Path, path: &str, content: &str) {
    let file = repository.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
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

fn proto_repository(extra_files: &[(&str, &str)]) -> TempDir {
    let files: Vec<(&str, &str)> = PROTO_PACKAGE_FILES
        .iter()
        .chain(extra_files)
        .copied()
        .collect();
    repository_with(&files)
}

fn diagnose_write_with_stderr(repository: &Path) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["diagnose", "--write"])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "diagnose failed: {stderr}");
    let written =
        std::fs::read_to_string(repository.join("soll.toml")).expect("diagnose wrote soll.toml");
    (written, stderr)
}

fn diagnose_write(repository: &Path) -> String {
    diagnose_write_with_stderr(repository).0
}

fn comment_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#') && !line.starts_with(HEADER_COMMENT))
        .collect()
}

fn stderr_lines_with<'a>(stderr: &'a str, words: &[&str]) -> Vec<&'a str> {
    stderr
        .lines()
        .filter(|line| words.iter().all(|word| line.contains(word)))
        .collect()
}

fn affected(repository: &Path, changed: &str) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn unresolved_count(envelope: &Value) -> usize {
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .filter(|error| {
            error["message"]
                .as_str()
                .is_some_and(|message| message.contains(UNRESOLVED_MARK))
        })
        .count()
}

fn selected_files(envelope: &Value) -> Vec<String> {
    let mut files: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect();
    files.sort_unstable();
    files
}

fn rules(written: &str) -> Vec<(String, Vec<String>)> {
    let parsed: toml::Value = toml::from_str(written).expect("the written soll.toml parses");
    let Some(section) = parsed
        .get("plugins")
        .and_then(|plugins| plugins.get("generated-sources"))
    else {
        return Vec::new();
    };
    section["rules"]
        .as_array()
        .expect("rules is an array")
        .iter()
        .map(|rule| {
            (
                rule["output"].as_str().expect("an output").to_string(),
                rule["sources"]
                    .as_array()
                    .expect("sources")
                    .iter()
                    .map(|source| source.as_str().expect("a source").to_string())
                    .collect(),
            )
        })
        .collect()
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn diagnose_write_creates_one_rule_for_the_workspace_package_with_generated_exports() {
    let repository = proto_repository(&[]);

    let written = diagnose_write(repository.path());

    assert_eq!(
        rules(&written),
        [(
            "packages/proto/src/generated/{path}_pb.d.ts".to_string(),
            strings(&["proto/{path}.proto", GENERATE_MJS])
        )],
        "{written}"
    );
}

#[test]
fn diagnose_write_reports_the_count_of_resolved_imports_of_a_rule_on_stderr_and_writes_no_comment()
{
    let repository = proto_repository(&[]);

    let (written, stderr) = diagnose_write_with_stderr(repository.path());

    assert_eq!(
        stderr_lines_with(
            &stderr,
            &[
                "2 unresolved",
                "packages/proto/src/generated/{path}_pb.d.ts"
            ]
        )
        .len(),
        1,
        "{stderr}"
    );
    assert_eq!(comment_lines(&written), Vec::<&str>::new(), "{written}");
}

#[test]
fn diagnose_write_writes_the_generated_sections_in_one_fixed_layout() {
    let repository = proto_repository(&[]);

    let written = diagnose_write(repository.path());

    assert!(
        written.ends_with(
            "\n[plugins.generated-sources]\nrules = [\n  { output = \"packages/proto/src/generated/{path}_pb.d.ts\", sources = [\"proto/{path}.proto\", \"packages/proto/scripts/generate.mjs\"] },\n]\n"
        ),
        "{written}"
    );
}

#[test]
fn diagnose_write_gives_a_missing_and_an_empty_soll_toml_the_same_text() {
    let header = |source: &str| {
        format!(
            "// @soll-generated\n// @soll-source {source}\n// @soll-hash 0000\n// @end-soll-generated\nconsole.log(1);\n"
        )
    };
    let files = [
        (".github/actions/a/dist/index.js", header("a")),
        (".github/actions/b/dist/index.js", header("b")),
        (
            ".github/actions/a/src/main.ts",
            "export const a = 1;\n".to_string(),
        ),
        (
            ".github/actions/b/src/main.ts",
            "export const b = 1;\n".to_string(),
        ),
        (".gitignore", "src/gen/\n".to_string()),
        (
            "src/app.ts",
            "import { A } from \"./gen/a_pb\";\nimport { B } from \"./gen/b_pb\";\nexport const app = [A, B];\n".to_string(),
        ),
        ("schemas/a.proto", "syntax = \"proto3\";\n".to_string()),
    ];
    let with_files = |extra: &[(&str, &str)]| {
        let mut all: Vec<(&str, &str)> = files
            .iter()
            .map(|(path, text)| (*path, text.as_str()))
            .collect();
        all.extend_from_slice(extra);
        all.extend(PROTO_PACKAGE_FILES);
        repository_with(&all)
    };
    let missing = with_files(&[]);
    let empty = with_files(&[("soll.toml", "")]);

    let from_missing = diagnose_write(missing.path());
    let from_empty = diagnose_write(empty.path());

    assert!(
        from_missing.contains("[plugins.generated]"),
        "{from_missing}"
    );
    assert!(
        from_missing.contains("[plugins.generated-sources]"),
        "{from_missing}"
    );
    assert_eq!(from_missing, from_empty);
}

#[test]
fn diagnose_write_makes_a_schema_change_select_the_importer_and_drops_the_unresolved_count() {
    let repository = proto_repository(&[]);
    let before = affected(repository.path(), USER_PROTO);
    assert_eq!(unresolved_count(&before), 2);
    assert_eq!(selected_files(&before), [USER_PROTO]);

    diagnose_write(repository.path());
    let after = affected(repository.path(), USER_PROTO);

    assert_eq!(unresolved_count(&after), 0, "{after}");
    let files = selected_files(&after);
    assert!(files.contains(&USER_PAGE.to_string()), "{files:?}");
    assert!(!files.contains(&ORDER_PAGE.to_string()), "{files:?}");
}

#[test]
fn diagnose_write_creates_one_rule_for_a_relative_import_into_an_ignored_directory() {
    let repository = repository_with(&[
        (".gitignore", "src/gen/\n"),
        (
            "src/app.ts",
            "import { User } from \"./gen/acme/user_pb.js\";\nexport const app = User;\n",
        ),
        ("schemas/acme/user.proto", "syntax = \"proto3\";\n"),
        ("src/other.ts", "export const other = 1;\n"),
    ]);

    let written = diagnose_write(repository.path());

    assert_eq!(
        rules(&written),
        [(
            "src/gen/{path}_pb.js".to_string(),
            strings(&["schemas/{path}.proto"])
        )],
        "{written}"
    );
}

#[test]
fn diagnose_write_writes_no_generated_sources_section_without_an_import_into_an_ignored_path() {
    let repository = repository_with(&[
        (".gitignore", "dist/\n"),
        (
            "src/app.ts",
            "import { other } from \"./other\";\nexport const app = other;\n",
        ),
        ("src/other.ts", "export const other = 1;\n"),
    ]);

    let written = diagnose_write(repository.path());

    assert!(!written.contains("generated-sources"), "{written}");
    assert!(!written.contains("plugins.generated"), "{written}");
}

#[test]
fn diagnose_write_reports_a_group_without_a_source_pattern_on_stderr_and_writes_no_comment() {
    let repository = repository_with(&[
        (".gitignore", "src/gen/\n"),
        (
            "src/app.ts",
            "import { A } from \"./gen/a_pb\";\nimport { B } from \"./gen/b_pb\";\nexport const app = [A, B];\n",
        ),
        ("schemas/a.proto", "syntax = \"proto3\";\n"),
    ]);

    let (written, stderr) = diagnose_write_with_stderr(repository.path());

    assert_eq!(rules(&written), []);
    assert_eq!(comment_lines(&written), Vec::<&str>::new(), "{written}");
    assert_eq!(
        stderr_lines_with(&stderr, &["2 unresolved", "src/gen", "no consistent"]).len(),
        1,
        "{stderr}"
    );
}

#[test]
fn diagnose_write_lists_the_header_files_of_the_generated_plugin_as_one_glob() {
    let header = |source: &str| {
        format!(
            "// @soll-generated\n// @soll-source {source}\n// @soll-hash 0000\n// @end-soll-generated\nconsole.log(1);\n"
        )
    };
    let repository = repository_with(&[
        (
            ".github/actions/a/dist/index.js",
            &header(".github/actions/a/src/main.ts"),
        ),
        (
            ".github/actions/b/dist/index.js",
            &header(".github/actions/b/src/main.ts"),
        ),
        (".github/actions/a/src/main.ts", "export const a = 1;\n"),
        (".github/actions/b/src/main.ts", "export const b = 1;\n"),
    ]);

    let written = diagnose_write(repository.path());

    let parsed: toml::Value = toml::from_str(&written).expect("the written soll.toml parses");
    assert_eq!(
        parsed["plugins"]["generated"]["files"]
            .as_array()
            .expect("files"),
        &[toml::Value::String(
            ".github/actions/*/dist/*.js".to_string()
        )],
        "{written}"
    );
}

#[test]
fn diagnose_write_output_is_valid_config_and_a_second_write_gives_the_same_bytes() {
    let repository = proto_repository(&[]);

    let first = diagnose_write(repository.path());
    let second = diagnose_write(repository.path());

    toml::from_str::<toml::Value>(&first).expect("the written soll.toml parses");
    let config = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("config")
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    assert!(config.status.success(), "{config:?}");
    assert_eq!(first, second);
    assert!(first.contains("generated-sources"), "{first}");
}

const USER_RULE_OUTPUT: &str = "packages/proto/src/generated/{path}_grpc_pb.ts";
const USER_GLOB: &str = "tools/*/dist/*.js";

fn add_user_entries(repository: &Path) {
    let path = repository.join("soll.toml");
    let mut parsed: toml::Value =
        toml::from_str(&std::fs::read_to_string(&path).expect("soll.toml")).expect("parses");
    let plugins = parsed["plugins"].as_table_mut().expect("plugins table");
    let rule: toml::Value = toml::from_str(&format!(
        "output = \"{USER_RULE_OUTPUT}\"\nsources = [\"proto/{{path}}.proto\"]\n"
    ))
    .expect("rule");
    plugins["generated-sources"]["rules"]
        .as_array_mut()
        .expect("rules")
        .push(rule);
    let generated: toml::Value =
        toml::from_str(&format!("files = [\"{USER_GLOB}\"]\n")).expect("generated");
    plugins.insert("generated".to_string(), generated);
    std::fs::write(&path, toml::to_string(&parsed).expect("serialises")).expect("writes");
}

fn generated_files(written: &str) -> Vec<String> {
    let parsed: toml::Value = toml::from_str(written).expect("the written soll.toml parses");
    parsed["plugins"]["generated"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file.as_str().expect("a glob").to_string())
        .collect()
}

#[test]
fn diagnose_write_keeps_a_hand_added_rule_and_glob_and_a_third_write_gives_the_same_bytes() {
    let repository = proto_repository(&[]);
    let first = diagnose_write(repository.path());
    add_user_entries(repository.path());

    let second = diagnose_write(repository.path());
    let third = diagnose_write(repository.path());

    let outputs: Vec<String> = rules(&second)
        .into_iter()
        .map(|(output, _)| output)
        .collect();
    assert_eq!(
        outputs,
        [rules(&first)[0].0.clone(), USER_RULE_OUTPUT.to_string()],
        "{second}"
    );
    assert_eq!(generated_files(&second), strings(&[USER_GLOB]), "{second}");
    assert_eq!(second, third);
}

#[test]
fn diagnose_write_prefers_a_hand_written_rule_over_a_detected_rule_with_the_same_output() {
    let repository = proto_repository(&[(
        "soll.toml",
        "[plugins.generated-sources]\nrules = [\n  { output = \"packages/proto/src/generated/{path}_pb.d.ts\", sources = [\"nowhere/{path}.proto\"] },\n]\n",
    )]);

    let written = diagnose_write(repository.path());

    assert_eq!(
        rules(&written),
        [(
            "packages/proto/src/generated/{path}_pb.d.ts".to_string(),
            strings(&["nowhere/{path}.proto"])
        )],
        "{written}"
    );
}

#[test]
fn diagnose_write_does_not_report_a_directory_that_a_hand_written_rule_covers() {
    let repository = repository_with(&[
        (".gitignore", "src/gen/\n"),
        (
            "src/app.ts",
            "import { A } from \"./gen/a_pb\";\nimport { B } from \"./gen/b_pb\";\nexport const app = [A, B];\n",
        ),
        ("schemas/a.proto", "syntax = \"proto3\";\n"),
        (
            "soll.toml",
            "[plugins.generated-sources]\nrules = [\n  { output = \"src/gen/{path}_pb.ts\", sources = [\"schemas/{path}.proto\"] },\n]\n",
        ),
    ]);

    let (written, stderr) = diagnose_write_with_stderr(repository.path());

    assert_eq!(
        rules(&written),
        [(
            "src/gen/{path}_pb.ts".to_string(),
            strings(&["schemas/{path}.proto"])
        )],
        "{written}"
    );
    assert_eq!(
        stderr_lines_with(&stderr, &["no consistent"]),
        Vec::<&str>::new(),
        "{stderr}"
    );
}

#[test]
fn diagnose_write_reports_a_directory_that_no_rule_covers_on_stderr() {
    let repository = repository_with(&[
        (".gitignore", "src/gen/\n"),
        (
            "src/app.ts",
            "import { A } from \"./gen/a_pb\";\nimport { B } from \"./gen/b_pb\";\nexport const app = [A, B];\n",
        ),
        ("schemas/a.proto", "syntax = \"proto3\";\n"),
        (
            "soll.toml",
            "[plugins.generated-sources]\nrules = [\n  { output = \"other/gen/{path}_pb.ts\", sources = [\"schemas/{path}.proto\"] },\n]\n",
        ),
    ]);

    let (written, stderr) = diagnose_write_with_stderr(repository.path());

    assert_eq!(comment_lines(&written), Vec::<&str>::new(), "{written}");
    assert_eq!(
        stderr_lines_with(&stderr, &["src/gen", "no consistent"]).len(),
        1,
        "{stderr}"
    );
}

#[test]
fn diagnose_write_reads_a_section_with_every_field_that_the_plugin_accepts() {
    let repository = proto_repository(&[(
        "soll.toml",
        "[plugins.generated]\nfiles = [\"tools/*/dist/*.js\"]\n\n[plugins.generated-sources]\nrules = [\n  { output = \"gen/{path}_pb.ts\", sources = [\"proto/{path}.proto\", \"scripts/generate.mjs\"] },\n]\n",
    )]);

    let written = diagnose_write(repository.path());

    assert!(
        rules(&written).contains(&(
            "gen/{path}_pb.ts".to_string(),
            strings(&["proto/{path}.proto", "scripts/generate.mjs"])
        )),
        "{written}"
    );
    assert_eq!(generated_files(&written), strings(&["tools/*/dist/*.js"]));
}

#[test]
fn diagnose_write_refuses_a_hand_written_rule_that_the_plugin_rejects() {
    let repository = proto_repository(&[(
        "soll.toml",
        "[plugins.generated-sources]\nrules = [\n  { output = \"gen/{path}_pb.ts\", sources = [\"proto/{name}.proto\"] },\n]\n",
    )]);

    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["diagnose", "--write"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("placeholder '{name}'"), "{stderr}");
}

#[test]
fn diagnose_write_adds_a_detected_glob_to_a_hand_added_glob_without_a_duplicate() {
    let header = "// @soll-generated\n// @soll-source src/main.ts\n// @soll-hash 0000\n// @end-soll-generated\nconsole.log(1);\n";
    let repository = repository_with(&[
        ("a/dist/index.js", header),
        ("src/main.ts", "export const a = 1;\n"),
        (
            "soll.toml",
            "[plugins.generated]\nfiles = [\"a/dist/*.js\", \"tools/*/dist/*.js\"]\n",
        ),
    ]);

    let written = diagnose_write(repository.path());

    assert_eq!(
        generated_files(&written),
        strings(&["a/dist/*.js", "tools/*/dist/*.js"]),
        "{written}"
    );
}

#[test]
fn diagnose_write_makes_no_rule_for_an_import_into_a_node_modules_directory() {
    let repository = repository_with(&[
        (".gitignore", "node_modules/\n"),
        (
            "src/app.ts",
            "import { A } from \"./node_modules/gen/a_pb\";\nexport const app = A;\n",
        ),
        ("schemas/gen/a.proto", "syntax = \"proto3\";\n"),
    ]);

    let written = diagnose_write(repository.path());

    assert_eq!(rules(&written), []);
    assert!(!written.contains("node_modules"), "{written}");
}

const STALE_MARKER: &str = "# no file matches this rule";
const STALE_RULE_OUTPUT: &str = "gen/{path}_gone.ts";
const STALE_GLOB: &str = "removed/*/dist/*.js";
const LIVE_GLOB: &str = "apps/*/src/*.ts";

const HAND_WRITTEN_CONFIG: &str = r#"# hand-written header
[resolve]
file-relative = false # keep this note
tsconfig-paths = true
workspaces = false
package-manager = true

[analysis]
rust-test-filters = true

[cache]
# Disable the source-versioned key.
source-versioned = false

[plugins.x]
mode = "strict"

[plugins.generated]
files = ["tools/*/dist/*.js"]
"#;

#[test]
fn diagnose_write_keeps_every_section_and_key_of_an_existing_soll_toml_that_it_does_not_own() {
    let fresh = diagnose_write(proto_repository(&[]).path());
    let repository = proto_repository(&[("soll.toml", HAND_WRITTEN_CONFIG)]);

    let written = diagnose_write(repository.path());

    let parsed: toml::Value = toml::from_str(&written).expect("the written soll.toml parses");
    let fresh_parsed: toml::Value = toml::from_str(&fresh).expect("the fresh soll.toml parses");
    assert_eq!(
        parsed["cache"]["source-versioned"].as_bool(),
        Some(false),
        "{written}"
    );
    assert_eq!(
        parsed["plugins"]["x"]["mode"].as_str(),
        Some("strict"),
        "{written}"
    );
    assert_eq!(
        parsed["analysis"]["rust-test-filters"].as_bool(),
        Some(true),
        "{written}"
    );
    assert_eq!(parsed["resolve"], fresh_parsed["resolve"], "{written}");
    assert_eq!(
        parsed["analysis"]["barrels"], fresh_parsed["analysis"]["barrels"],
        "{written}"
    );
    assert_eq!(
        generated_files(&written),
        strings(&["tools/*/dist/*.js"]),
        "{written}"
    );
    assert_eq!(rules(&written), rules(&fresh), "{written}");
    assert!(written.contains("# hand-written header"), "{written}");
    assert!(
        written.contains("# Disable the source-versioned key."),
        "{written}"
    );
    assert!(written.contains("# keep this note"), "{written}");
}

#[test]
fn diagnose_write_removes_the_tsconfig_paths_key_that_has_no_effect() {
    let repository = proto_repository(&[(
        "soll.toml",
        "[resolve]\ntsconfig-paths = true\nworkspaces = false\n",
    )]);

    let written = diagnose_write(repository.path());

    let parsed: toml::Value = toml::from_str(&written).expect("the written soll.toml parses");
    assert_eq!(parsed["resolve"].get("tsconfig-paths"), None, "{written}");
}

#[test]
fn diagnose_write_gives_the_same_bytes_on_a_second_write_of_a_hand_written_soll_toml() {
    let repository = proto_repository(&[("soll.toml", HAND_WRITTEN_CONFIG)]);

    let first = diagnose_write(repository.path());
    let second = diagnose_write(repository.path());

    assert_eq!(first, second);
}

#[test]
fn diagnose_write_keeps_an_unknown_plugin_table_next_to_the_detected_plugin_keys() {
    let repository = repository_with(&[
        ("src/lib.rs", "pub fn lib() {}\n"),
        ("src/main.rs", "mod lib;\nfn main() {}\n"),
        (
            "Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        ),
        ("soll.toml", "[plugins.x]\nmode = \"strict\"\n"),
    ]);

    let written = diagnose_write(repository.path());

    let parsed: toml::Value = toml::from_str(&written).expect("the written soll.toml parses");
    assert_eq!(
        parsed["plugins"]["x"]["mode"].as_str(),
        Some("strict"),
        "{written}"
    );
}

#[test]
fn diagnose_write_reports_a_rule_and_a_glob_that_match_no_file_on_stderr_and_keeps_them() {
    let repository = proto_repository(&[(
        "soll.toml",
        &format!(
            "[plugins.generated]\nfiles = [\n  \"{STALE_GLOB}\",\n  \"{LIVE_GLOB}\",\n]\n\n[plugins.generated-sources]\nrules = [\n  {{ output = \"{STALE_RULE_OUTPUT}\", sources = [\"removed/{{path}}.proto\"] }},\n  {{ output = \"{USER_RULE_OUTPUT}\", sources = [\"proto/{{path}}.proto\"] }},\n]\n"
        ),
    )]);

    let (written, stderr) = diagnose_write_with_stderr(repository.path());
    let (again, again_stderr) = diagnose_write_with_stderr(repository.path());

    assert_eq!(
        stderr_lines_with(&stderr, &["no file matches"]).len(),
        2,
        "{stderr}"
    );
    assert_eq!(
        stderr_lines_with(&stderr, &["no file matches", STALE_GLOB]).len(),
        1,
        "{stderr}"
    );
    assert_eq!(
        stderr_lines_with(&stderr, &["no file matches", STALE_RULE_OUTPUT]).len(),
        1,
        "{stderr}"
    );
    assert_eq!(comment_lines(&written), Vec::<&str>::new(), "{written}");
    assert_eq!(
        generated_files(&written),
        strings(&[STALE_GLOB, LIVE_GLOB]),
        "{written}"
    );
    let outputs: Vec<String> = rules(&written)
        .into_iter()
        .map(|(output, _)| output)
        .collect();
    assert_eq!(
        outputs[..2],
        [STALE_RULE_OUTPUT.to_string(), USER_RULE_OUTPUT.to_string()]
    );
    assert_eq!(written, again);
    assert_eq!(stderr, again_stderr);
}

#[test]
fn diagnose_write_keeps_a_hand_written_comment_that_looks_like_a_former_note() {
    let comments = [
        STALE_MARKER,
        "# 7 unresolved import(s) resolved by this rule",
        "# 3 unresolved import(s) into the ignored directory gen have no consistent source pattern",
    ];
    let repository = proto_repository(&[(
        "soll.toml",
        &format!(
            "[plugins.generated-sources]\nrules = [\n  {}\n  {}\n  {{ output = \"{USER_RULE_OUTPUT}\", sources = [\"proto/{{path}}.proto\"] }},\n]\n{}\n",
            comments[0], comments[1], comments[2]
        ),
    )]);

    let written = diagnose_write(repository.path());
    let again = diagnose_write(repository.path());

    assert_eq!(comment_lines(&written), comments, "{written}");
    assert_eq!(written, again);
}

#[test]
fn diagnose_write_keeps_a_rule_that_is_written_as_an_array_of_tables() {
    let repository = proto_repository(&[(
        "soll.toml",
        "[cache]\nsource-versioned = false\n\n[[plugins.generated-sources.rules]]\noutput = \"gen/{path}_pb.ts\"\nsources = [\"proto/{path}.proto\"]\n",
    )]);

    let written = diagnose_write(repository.path());

    let parsed: toml::Value = toml::from_str(&written).expect("the written soll.toml parses");
    assert_eq!(
        parsed["cache"]["source-versioned"].as_bool(),
        Some(false),
        "{written}"
    );
    assert!(
        rules(&written).contains(&(
            "gen/{path}_pb.ts".to_string(),
            strings(&["proto/{path}.proto"])
        )),
        "{written}"
    );
    assert_eq!(rules(&written).len(), 2, "{written}");
}

struct CountingFs {
    reads: Mutex<HashMap<PathBuf, usize>>,
}

impl CountingFs {
    fn manifest_reads(&self, suffix: &str) -> usize {
        let reads = self.reads.lock().expect("the read counts");
        reads
            .iter()
            .filter(|(path, _)| path.ends_with(suffix))
            .map(|(_, count)| count)
            .sum()
    }
}

impl Vfs for CountingFs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        *self
            .reads
            .lock()
            .expect("the read counts")
            .entry(path.to_path_buf())
            .or_default() += 1;
        OsFs.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        OsFs.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        OsFs.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        OsFs.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        OsFs.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        OsFs.file_size(path)
    }
}

#[test]
fn detect_reads_the_package_json_of_a_package_once_for_many_unresolved_imports() {
    let importers: Vec<(String, String)> = (0..6)
        .flat_map(|index| {
            let name = format!("m{index}");
            [
                (
                    format!("apps/web/src/{name}-a.ts"),
                    format!("import {{ M }} from \"@acme/proto/acme/v1/{name}\";\nexport const a = M;\n"),
                ),
                (
                    format!("apps/web/src/{name}-b.ts"),
                    format!("import {{ M }} from \"@acme/proto/acme/v1/{name}\";\nexport const b = M;\n"),
                ),
            ]
        })
        .collect();
    let extra: Vec<(&str, &str)> = importers
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    let repository = proto_repository(&extra);
    let build = build_graph_for_diagnose(
        repository.path(),
        &OsFs,
        &PluginRegistry::new().with_defaults(),
        SollConfig::all_provisions(),
    )
    .expect("the diagnose build");
    let counting = CountingFs {
        reads: Mutex::new(HashMap::new()),
    };

    GeneratedSetup::detect(&build, repository.path(), &counting);

    assert_eq!(counting.manifest_reads("packages/proto/package.json"), 1);
}
