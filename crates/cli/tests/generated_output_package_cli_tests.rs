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

fn selected(files: &[(&str, &str)], changed: &str) -> Vec<String> {
    let repository = repository(files);
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--task", "test", "--changed", changed])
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

fn workspace_files<'a>(db_manifest: &'a str, import: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        (
            "package.json",
            r#"{ "name": "root", "private": true, "workspaces": ["packages/*"] }"#,
        ),
        (".gitignore", "generated/\n"),
        ("packages/db/package.json", db_manifest),
        (
            "packages/db/prisma/schema.prisma",
            "model Post { id Int @id }\n",
        ),
        ("packages/db/src/seed.ts", "export const seed = 1;\n"),
        (
            "packages/app/package.json",
            r#"{ "name": "@a/app", "dependencies": { "@a/db": "*" } }"#,
        ),
        ("packages/app/a.test.ts", import),
        ("packages/other/package.json", r#"{ "name": "@a/other" }"#),
        ("packages/other/src/x.ts", "export const x = 1;\n"),
        (
            "packages/other/b.test.ts",
            "import { x } from \"./src/x\";\nconsole.log(x);\n",
        ),
    ]
}

fn assert_workspace_link(db_manifest: &str, import: &str) {
    let files = workspace_files(db_manifest, import);
    for changed in ["packages/db/src/seed.ts", "packages/db/package.json"] {
        let selected = selected(&files, changed);
        assert!(
            selected.iter().any(|path| path == "packages/app/a.test.ts"),
            "{changed}: {selected:?}"
        );
        assert!(
            selected
                .iter()
                .all(|path| path != "packages/other/b.test.ts"),
            "{changed}: {selected:?}"
        );
    }
    let selected = selected(&files, "packages/other/src/x.ts");
    assert!(
        selected.iter().all(|path| path != "packages/app/a.test.ts"),
        "{selected:?}"
    );
}

#[test]
fn generated_output_package_main_into_an_unwritten_output_keeps_the_package_link() {
    assert_workspace_link(
        r#"{ "name": "@a/db", "main": "generated/prisma/index.js" }"#,
        "import { PrismaClient } from \"@a/db\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_exports_into_an_unwritten_output_keeps_the_package_link() {
    assert_workspace_link(
        r#"{ "name": "@a/db", "exports": { ".": "./generated/prisma/client.ts" } }"#,
        "import { PrismaClient } from \"@a/db\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_subpath_of_an_unwritten_output_keeps_the_package_link() {
    assert_workspace_link(
        r#"{ "name": "@a/db" }"#,
        "import { PrismaClient } from \"@a/db/generated/prisma\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_export_subpath_into_an_unwritten_output_keeps_the_package_link() {
    assert_workspace_link(
        r#"{ "name": "@a/db", "exports": { "./client": "./generated/prisma/client.ts" } }"#,
        "import { PrismaClient } from \"@a/db/client\";\nconsole.log(PrismaClient);\n",
    );
}

fn committed_files<'a>(output: &'a str, import: &'a str) -> Vec<(&'a str, &'a str)> {
    vec![
        ("prisma/schema.prisma", "model Post { id Int @id }\n"),
        (output, "exports.PrismaClient = class {};\n"),
        ("src/a.test.ts", import),
        ("src/b.test.ts", "console.log(1);\n"),
    ]
}

fn assert_committed_output(output: &str, import: &str) {
    let files = committed_files(output, import);
    let selected = selected(&files, output);
    assert!(
        selected.iter().any(|path| path == "src/a.test.ts"),
        "{output}: {selected:?}"
    );
    assert!(
        selected.iter().all(|path| path != "src/b.test.ts"),
        "{output}: {selected:?}"
    );
}

#[test]
fn generated_output_package_committed_index_js_is_the_target_of_the_import() {
    assert_committed_output(
        "generated/prisma/index.js",
        "import { PrismaClient } from \"../generated/prisma\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_committed_client_js_is_the_target_of_the_import() {
    assert_committed_output(
        "generated/prisma/client.js",
        "import { PrismaClient } from \"../generated/prisma/client\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_committed_client_index_js_is_the_target_of_the_import() {
    assert_committed_output(
        "generated/prisma/client/index.js",
        "import { PrismaClient } from \"../generated/prisma/client\";\nconsole.log(PrismaClient);\n",
    );
}

#[test]
fn generated_output_package_committed_main_of_the_output_directory_is_the_target() {
    let import =
        "import { PrismaClient } from \"../generated/prisma\";\nconsole.log(PrismaClient);\n";
    let mut files = committed_files("generated/prisma/m.js", import);
    files.push((
        "generated/prisma/package.json",
        r#"{ "name": "prisma-client", "main": "m.js" }"#,
    ));
    let selected = selected(&files, "generated/prisma/m.js");
    assert!(
        selected.iter().any(|path| path == "src/a.test.ts"),
        "{selected:?}"
    );
    assert!(
        selected.iter().all(|path| path != "src/b.test.ts"),
        "{selected:?}"
    );
}

#[test]
fn generated_output_package_schema_change_selects_the_importer_of_an_unwritten_output() {
    let files = workspace_files(
        r#"{ "name": "@a/db", "main": "generated/prisma/index.js" }"#,
        "import { PrismaClient } from \"@a/db\";\nconsole.log(PrismaClient);\n",
    );

    let selected = selected(&files, "packages/db/prisma/schema.prisma");

    assert!(
        selected.iter().any(|path| path == "packages/app/a.test.ts"),
        "{selected:?}"
    );
    assert!(
        selected
            .iter()
            .all(|path| path != "packages/other/b.test.ts"),
        "{selected:?}"
    );
}

const ROOT_PATHS: &str = r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@a/db": ["./stubs/db.ts"], "@a/db/*": ["./stubs/*"] } } }"#;

fn assert_selects_only_the_importer(files: &[(&str, &str)], changed: &str, importer: &str) {
    let selected = selected(files, changed);
    assert!(
        selected.iter().any(|path| path == importer),
        "{changed}: {selected:?}"
    );
    assert!(
        selected
            .iter()
            .all(|path| path != "packages/other/b.test.ts" && path != "src/b.test.ts"),
        "{changed}: {selected:?}"
    );
}

#[test]
fn generated_output_resolver_order_root_tsconfig_paths_over_main_into_an_unwritten_output() {
    let mut files = workspace_files(
        r#"{ "name": "@a/db", "main": "generated/prisma/index.js" }"#,
        "import { db } from \"@a/db\";\nconsole.log(db);\n",
    );
    files.push(("tsconfig.json", ROOT_PATHS));
    files.push(("stubs/db.ts", "export const db = 1;\n"));

    assert_selects_only_the_importer(&files, "stubs/db.ts", "packages/app/a.test.ts");
}

#[test]
fn generated_output_resolver_order_root_tsconfig_paths_over_an_export_subpath() {
    let mut files = workspace_files(
        r#"{ "name": "@a/db", "exports": { "./client": "./generated/prisma/index.js" } }"#,
        "import { client } from \"@a/db/client\";\nconsole.log(client);\n",
    );
    files.push(("tsconfig.json", ROOT_PATHS));
    files.push(("stubs/client.ts", "export const client = 1;\n"));

    assert_selects_only_the_importer(&files, "stubs/client.ts", "packages/app/a.test.ts");
}

#[test]
fn generated_output_resolver_order_package_tsconfig_paths_over_main_into_an_unwritten_output() {
    let mut files = workspace_files(
        r#"{ "name": "@a/db", "main": "generated/prisma/index.js" }"#,
        "import { db } from \"@a/db\";\nconsole.log(db);\n",
    );
    files.push((
        "packages/app/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@a/db": ["./stubs/db.ts"] } } }"#,
    ));
    files.push(("packages/app/stubs/db.ts", "export const db = 1;\n"));

    assert_selects_only_the_importer(&files, "packages/app/stubs/db.ts", "packages/app/a.test.ts");
}

#[test]
fn generated_output_resolver_order_committed_declaration_file_in_a_client_directory() {
    let files = committed_files(
        "generated/prisma/client/index.d.ts",
        "import { PrismaClient } from \"../generated/prisma/client\";\nconsole.log(PrismaClient);\n",
    );

    assert_selects_only_the_importer(
        &files,
        "generated/prisma/client/index.d.ts",
        "src/a.test.ts",
    );
}

#[test]
fn generated_output_resolver_order_committed_declaration_file_in_the_output_directory() {
    let files = committed_files(
        "generated/prisma/index.d.ts",
        "import { PrismaClient } from \"../generated/prisma\";\nconsole.log(PrismaClient);\n",
    );

    assert_selects_only_the_importer(&files, "generated/prisma/index.d.ts", "src/a.test.ts");
}

#[test]
fn generated_output_resolver_order_module_suffix_file_of_a_client_import() {
    let mut files = committed_files(
        "generated/prisma/client.web.ts",
        "import { PrismaClient } from \"../generated/prisma/client\";\nconsole.log(PrismaClient);\n",
    );
    files.push((
        "tsconfig.json",
        r#"{ "compilerOptions": { "moduleSuffixes": [".web", ""] } }"#,
    ));

    assert_selects_only_the_importer(&files, "generated/prisma/client.web.ts", "src/a.test.ts");
}
