use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const FILES: [(&str, &str); 22] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*"] }"#,
    ),
    ("apps/kit/package.json", r#"{ "name": "@acme/kit" }"#),
    ("apps/kit/svelte.config.js", "export default {};\n"),
    (
        "apps/kit/src/routes/posts/[id]/+page.ts",
        "import type { PageLoad } from \"./$types\";\nexport const load: PageLoad = () => ({});\n",
    ),
    (
        "apps/kit/src/routes/posts/[id]/+layout.ts",
        "export const prerender = true;\n",
    ),
    (
        "apps/kit/src/routes/posts/[id]/page.test.ts",
        "import { load } from \"./+page\";\nconsole.log(load);\n",
    ),
    (
        "apps/kit/src/routes/+layout.ts",
        "import type { LayoutLoad } from \"./$types\";\nexport const load: LayoutLoad = () => ({});\n",
    ),
    (
        "apps/kit/src/routes/layout.test.ts",
        "import { load } from \"./+layout\";\nconsole.log(load);\n",
    ),
    ("apps/kit/src/lib/other.ts", "export const other = 1;\n"),
    (
        "apps/kit/src/lib/other.test.ts",
        "import { other } from \"./other\";\nconsole.log(other);\n",
    ),
    ("apps/second/package.json", r#"{ "name": "@acme/second" }"#),
    ("apps/second/svelte.config.js", "export default {};\n"),
    (
        "apps/nuxt/package.json",
        r#"{ "name": "@acme/nuxt" }"#,
    ),
    ("apps/nuxt/nuxt.config.ts", "export default {};\n"),
    (
        "apps/nuxt/eslint.config.js",
        "import config from \"./.nuxt/eslint.config.mjs\";\nexport default config;\n",
    ),
    (
        "apps/nuxt/eslint.test.ts",
        "import config from \"./eslint.config.js\";\nconsole.log(config);\n",
    ),
    ("apps/db/package.json", r#"{ "name": "@acme/db" }"#),
    ("apps/db/prisma/schema.prisma", "model Post { id Int @id }\n"),
    (
        "apps/db/src/prisma.ts",
        "import { PrismaClient } from \"../generated/prisma\";\nexport const prisma = new PrismaClient();\n",
    ),
    (
        "apps/db/src/prisma.test.ts",
        "import { prisma } from \"./prisma\";\nconsole.log(prisma);\n",
    ),
    (
        "apps/db/src/missing.ts",
        "import { Client } from \"../generated/other\";\nexport const client = Client;\n",
    ),
    (".gitignore", "generated\n.nuxt\n.svelte-kit\n"),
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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn errors(&self) -> Vec<&str> {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| error["message"].as_str())
            .collect()
    }

    fn files(&self) -> Vec<&str> {
        self.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect()
    }
}

fn soll(repository: &Path, changed: &str) -> SollRun {
    soll_task(repository, changed, "test")
}

fn soll_task(repository: &Path, changed: &str, task: &str) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--strict", "--task", task, "--changed", changed])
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

fn unresolved_imports(run: &SollRun) -> Vec<&str> {
    run.errors()
        .into_iter()
        .filter(|message| message.starts_with("cannot resolve"))
        .collect()
}

fn selects(changed: &str, test: &str) -> bool {
    let repository = repository();
    let run = soll(repository.path(), changed);
    run.files().contains(&test)
}

fn typecheck_selects(changed: &str, file: &str) -> bool {
    let repository = repository();
    let run = soll_task(repository.path(), changed, "typecheck");
    run.files().contains(&file)
}

#[test]
fn generated_builtin_cli_generated_files_of_known_generators_are_not_unresolved_imports() {
    let repository = repository();

    let run = soll(repository.path(), "apps/kit/svelte.config.js");

    let errors = unresolved_imports(&run);
    for specifier in [
        "./$types",
        "./.nuxt/eslint.config.mjs",
        "../generated/prisma",
    ] {
        assert!(
            errors.iter().all(|message| !message.contains(specifier)),
            "{specifier}: {errors:?}"
        );
    }
}

#[test]
fn generated_builtin_cli_change_to_the_svelte_config_selects_the_typecheck_of_a_route() {
    assert!(typecheck_selects(
        "apps/kit/svelte.config.js",
        "apps/kit/src/routes/posts/[id]/+page.ts"
    ));
}

#[test]
fn generated_builtin_cli_change_to_a_route_file_selects_the_typecheck_of_the_route_that_imports_its_types(
) {
    assert!(typecheck_selects(
        "apps/kit/src/routes/posts/[id]/+layout.ts",
        "apps/kit/src/routes/posts/[id]/+page.ts"
    ));
}

#[test]
fn generated_builtin_cli_change_to_the_nuxt_config_selects_the_test_of_the_eslint_config() {
    assert!(selects(
        "apps/nuxt/nuxt.config.ts",
        "apps/nuxt/eslint.test.ts"
    ));
}

#[test]
fn generated_builtin_cli_change_to_the_prisma_schema_selects_the_test_of_the_client_user() {
    assert!(selects(
        "apps/db/prisma/schema.prisma",
        "apps/db/src/prisma.test.ts"
    ));
}

#[test]
fn generated_builtin_cli_control_tests_of_other_files_and_other_apps_are_not_selected() {
    assert!(!selects(
        "apps/kit/svelte.config.js",
        "apps/kit/src/lib/other.test.ts"
    ));
    assert!(!selects(
        "apps/second/svelte.config.js",
        "apps/kit/src/routes/posts/[id]/page.test.ts"
    ));
    assert!(!selects(
        "apps/nuxt/nuxt.config.ts",
        "apps/kit/src/routes/layout.test.ts"
    ));
    assert!(!selects(
        "apps/db/prisma/schema.prisma",
        "apps/nuxt/eslint.test.ts"
    ));
}

#[test]
fn generated_builtin_cli_import_of_an_unknown_generated_directory_stays_an_error() {
    let repository = repository();

    let run = soll(repository.path(), "apps/db/prisma/schema.prisma");

    let errors = unresolved_imports(&run);
    assert!(
        errors
            .iter()
            .any(|message| message.contains("../generated/other")),
        "{errors:?}"
    );
    assert_eq!(run.exit_code, Some(1));
}
