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

fn selected(files: &[(&str, &str)], changed: &str) -> Vec<String> {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed, "--no-cache"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

const PACKAGE: &str = r#"{ "name": "app", "devDependencies": { "vitest": "^3.0.0" } }"#;

const PROTO_RULE: &str = r#"[plugins.generated-sources]
rules = [
  { output = "src/gen/{path}_pb.ts", sources = ["proto/{path}.proto"] },
]
"#;

fn proto_rule_selects_the_test(extra: &[(&str, &str)]) -> bool {
    let mut files = vec![
        ("package.json", PACKAGE),
        ("soll.toml", PROTO_RULE),
        ("proto/a.proto", "syntax = \"proto3\";\n"),
        (
            "src/a.test.ts",
            "import { a } from \"./gen/a_pb\";\nconsole.log(a);\n",
        ),
    ];
    files.extend_from_slice(extra);
    selected(&files, "proto/a.proto")
        .iter()
        .any(|path| path == "src/a.test.ts")
}

#[test]
fn a_user_rule_output_is_linked_beside_a_script_file() {
    let missed: Vec<&str> = [
        "src/gen/a_pb.js",
        "src/gen/a_pb.jsx",
        "src/gen/a_pb.mjs",
        "src/gen/a_pb.cjs",
    ]
    .into_iter()
    .filter(|script| !proto_rule_selects_the_test(&[(script, "export const a = 1;\n")]))
    .collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn a_user_rule_output_is_linked_beside_a_script_index_file() {
    let missed: Vec<&str> = [
        "src/gen/a_pb/index.js",
        "src/gen/a_pb/index.jsx",
        "src/gen/a_pb/index.mjs",
        "src/gen/a_pb/index.cjs",
    ]
    .into_iter()
    .filter(|index| !proto_rule_selects_the_test(&[(index, "export const a = 1;\n")]))
    .collect();
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
fn a_user_rule_output_is_linked_beside_a_directory_package_main() {
    assert!(proto_rule_selects_the_test(&[
        ("src/gen/a_pb/package.json", r#"{ "main": "impl.js" }"#),
        ("src/gen/a_pb/impl.js", "export const a = 1;\n"),
    ]));
}

fn prisma_user_rule_selects_the_test(output: &str) -> bool {
    let rule = format!(
        "[plugins.generated-sources]\nrules = [\n  {{ output = \"{output}\", sources = [\"scripts/gen.mjs\"] }},\n]\n"
    );
    let files = [
        ("package.json", PACKAGE),
        ("soll.toml", rule.as_str()),
        ("prisma/schema.prisma", "model Post { id Int @id }\n"),
        ("scripts/gen.mjs", "export {};\n"),
        (
            "src/a.test.ts",
            "import { client } from \"../generated/prisma/client\";\nconsole.log(client);\n",
        ),
    ];
    selected(&files, "scripts/gen.mjs")
        .iter()
        .any(|path| path == "src/a.test.ts")
}

#[test]
fn a_user_rule_output_is_kept_when_a_built_in_rule_matches_an_earlier_candidate() {
    let missed: Vec<&str> = [
        "generated/prisma/{file}.ts",
        "generated/prisma/client.ts",
        "generated/prisma/client/index.ts",
    ]
    .into_iter()
    .filter(|output| !prisma_user_rule_selects_the_test(output))
    .collect();
    assert!(missed.is_empty(), "{missed:?}");
}
