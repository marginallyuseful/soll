use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const MAIN_TS: &str = "apps/web/src/main.ts";
const SYNTHETIC_FILES: [(&str, &str); 9] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        MAIN_TS,
        r#"import { helper } from "./helper";
import { Button } from "@acme/ui";
import { extra } from "@acme/ui/extra";
import React from "react";
import { Client } from "@acme/api-client/generated/client";
import { ApiClient } from "@acme/api-client";
import { manifest } from "../dist/manifest.js";
"#,
    ),
    ("apps/web/src/helper.ts", "export const helper = 1;"),
    (
        "packages/ui/package.json",
        r#"{
            "name": "@acme/ui",
            "main": "src/index.ts",
            "exports": { ".": "./src/index.ts", "./extra": "./src/extra.ts" }
        }"#,
    ),
    ("packages/ui/src/index.ts", "export const Button = 1;"),
    ("packages/ui/src/extra.ts", "export const extra = 2;"),
    (
        "packages/api-client/package.json",
        r#"{
            "name": "@acme/api-client",
            "main": "dist/index.js",
            "exports": { ".": "./dist/index.js", "./generated/*": "./generated/*.ts" }
        }"#,
    ),
    ("packages/api-client/schema.json", "{}"),
];

const UNRESOLVED_IMPORTS: [&str; 3] = [
    "apps/web/src/main.ts:5:1 cannot resolve '@acme/api-client/generated/client' from \
     'apps/web/src/main.ts': workspace package '@acme/api-client' has no source file for this \
     subpath",
    "apps/web/src/main.ts:6:1 cannot resolve '@acme/api-client' from 'apps/web/src/main.ts': \
     workspace package '@acme/api-client' has no source entry file",
    "apps/web/src/main.ts:7:1 cannot resolve '../dist/manifest.js' from 'apps/web/src/main.ts': \
     no discovered source file matches the relative path",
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
    for (path, content) in SYNTHETIC_FILES {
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
        exit_code: output.status.code(),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

#[test]
fn unresolved_evidence_cli_affected_reports_each_unresolved_import_with_its_location() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["affected", "--changed", MAIN_TS]);

    assert_eq!(run.errors(), UNRESOLVED_IMPORTS);
    assert_eq!(run.exit_code, Some(0));
}

#[test]
fn unresolved_evidence_cli_strict_run_fails_on_a_cold_and_on_a_warm_cache() {
    let repository = synthetic_repository();
    let strict = ["affected", "--changed", MAIN_TS, "--strict"];

    let cold = soll(repository.path(), &strict);
    let warm = soll(repository.path(), &strict);

    assert_eq!(cold.errors(), UNRESOLVED_IMPORTS);
    assert_eq!(cold.exit_code, Some(1));
    assert_eq!(warm.errors(), UNRESOLVED_IMPORTS);
    assert_eq!(warm.exit_code, Some(1));
}

#[test]
fn unresolved_evidence_cli_subpath_change_reaches_the_importer() {
    let repository = synthetic_repository();

    let run = soll(
        repository.path(),
        &["affected", "--changed", "packages/ui/src/extra.ts"],
    );

    assert_eq!(run.paths("files"), [MAIN_TS, "packages/ui/src/extra.ts"]);
}

#[test]
fn unresolved_evidence_cli_inspect_shows_traced_and_unresolved_edges() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", MAIN_TS]);

    assert_eq!(
        run.edge("@acme/ui/extra"),
        ("packages/ui/src/extra.ts", "Resolved")
    );
    for specifier in [
        "@acme/api-client/generated/client",
        "@acme/api-client",
        "../dist/manifest.js",
    ] {
        assert_eq!(run.edge(specifier), (specifier, "Unresolved"));
    }
}

#[test]
fn unresolved_evidence_cli_inspect_reports_each_unresolved_import_with_its_location() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", MAIN_TS]);

    assert_eq!(run.errors(), UNRESOLVED_IMPORTS);
}

fn codes_and_helps(run: &SollRun) -> Vec<(String, Value)> {
    run.envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .map(|error| {
            (
                error["code"].as_str().unwrap_or("-").to_string(),
                error["help"].clone(),
            )
        })
        .collect()
}

#[test]
fn unresolved_evidence_cli_affected_keeps_the_generic_code_for_typescript() {
    let repository = synthetic_repository();

    let affected = soll(repository.path(), &["affected", "--changed", MAIN_TS]);
    let inspect = soll(repository.path(), &["inspect", MAIN_TS]);

    let generic = vec![("DIAGNOSTIC".to_string(), Value::Null); UNRESOLVED_IMPORTS.len()];
    assert_eq!(codes_and_helps(&affected), generic);
    assert_eq!(codes_and_helps(&inspect), generic);
}
