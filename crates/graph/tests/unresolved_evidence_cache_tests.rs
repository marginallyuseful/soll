use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::error::ErrorCode;
use soll_core::OsFs;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::cached_builder::{CachedBuildResult, CachedGraphBuilder};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::EdgeKind;
use soll_store::git_cache::{GitCache, ManifestWriteData};
use soll_store::types::{CachedCacheScope, CachedResolution, ResolutionCacheEntry};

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

fn synthetic_repository() -> tempfile::TempDir {
    let repository = tempfile::TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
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

fn cached_build(root: &Path, cache: GitCache, soll_build: &str) -> CachedBuildResult {
    CachedGraphBuilder::new(root, SollConfig::default())
        .with_git_cache(Arc::new(cache))
        .with_source_hash(soll_build.to_string())
        .build(&OsFs, &mut ReducerCache::new())
        .expect("the graph builds")
}

fn unresolved_import_messages(root: &Path) -> Vec<String> {
    let cache = GitCache::open(root).expect("the repository has a cache");
    let built = cached_build(root, cache, "one soll build");
    let mut messages: Vec<String> = built
        .result
        .diagnostics
        .diagnostics()
        .iter()
        .filter(|diagnostic| diagnostic.code == ErrorCode::UnresolvedImport)
        .map(|diagnostic| {
            format!(
                "{}:{} {}",
                diagnostic.location.map_or(0, |location| location.line),
                diagnostic.location.map_or(0, |location| location.column),
                diagnostic.message
            )
        })
        .collect();
    messages.sort_unstable();
    messages
}

fn target_of(built: &CachedBuildResult, specifier: &str) -> (String, EdgeKind) {
    let interner = &built.result.interner;
    let main = interner
        .lookup(MAIN_TS)
        .map(soll_core::FileId::new)
        .expect("the fixture has main.ts");
    let targets: Vec<(String, EdgeKind)> = built
        .result
        .graph
        .imports(main)
        .filter(|edge| {
            edge.raw_specifier
                .is_some_and(|raw| raw.resolve(interner) == specifier)
        })
        .map(|edge| (edge.to.resolve(interner).to_string(), edge.kind))
        .collect();
    assert_eq!(targets.len(), 1, "one edge for {specifier}: {targets:?}");
    targets[0].clone()
}

#[test]
fn unresolved_evidence_cache_warm_run_reports_the_same_unresolved_imports() {
    let repository = synthetic_repository();
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");

    let cold = unresolved_import_messages(&root);
    let warm = unresolved_import_messages(&root);

    assert_eq!(
        cold,
        vec![
            "5:1 cannot resolve '@acme/api-client/generated/client' from 'apps/web/src/main.ts': \
             workspace package '@acme/api-client' has no source file for this subpath",
            "6:1 cannot resolve '@acme/api-client' from 'apps/web/src/main.ts': \
             workspace package '@acme/api-client' has no source entry file",
            "7:1 cannot resolve '../dist/manifest.js' from 'apps/web/src/main.ts': \
             no discovered source file matches the relative path",
        ]
    );
    assert_eq!(warm, cold);
}

#[test]
fn unresolved_evidence_cache_every_later_run_reports_the_same_unresolved_imports() {
    let repository = synthetic_repository();
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");

    let runs: Vec<Vec<String>> = (0..4).map(|_| unresolved_import_messages(&root)).collect();

    assert_eq!(runs[0].len(), 3);
    for (run, messages) in runs.iter().enumerate() {
        assert_eq!(messages, &runs[0], "run {run}");
    }
}

#[test]
fn unresolved_evidence_cache_resolutions_of_another_soll_build_are_not_reused() {
    let repository = synthetic_repository();
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");
    let cache = GitCache::open(&root).expect("the repository has a cache");
    write_manifest_of_an_earlier_build(&cache, &SollConfig::default());

    let built = cached_build(&root, cache, "the current soll build");

    assert_eq!(
        target_of(&built, "@acme/ui/extra"),
        ("packages/ui/src/extra.ts".to_string(), EdgeKind::Resolved)
    );
}

#[test]
fn unresolved_evidence_cache_resolutions_of_an_earlier_build_are_not_reused_without_source_versioning(
) {
    let repository = synthetic_repository();
    let root = repository
        .path()
        .canonicalize()
        .expect("the repository path resolves");
    let cache = GitCache::open(&root).expect("the repository has a cache");
    let mut config = SollConfig::default();
    config.cache.source_versioned = false;
    write_manifest_of_an_earlier_build(&cache, &config);

    let built = CachedGraphBuilder::new(&root, config)
        .with_git_cache(Arc::new(cache))
        .with_source_hash("the current soll build".to_string())
        .build(&OsFs, &mut ReducerCache::new())
        .expect("the graph builds");

    assert_eq!(
        target_of(&built, "@acme/ui/extra"),
        ("packages/ui/src/extra.ts".to_string(), EdgeKind::Resolved)
    );
}

fn write_manifest_of_an_earlier_build(cache: &GitCache, config: &SollConfig) {
    let subpath_dropped_by_an_earlier_build = ResolutionCacheEntry {
        key: "apps/web/src\0@acme/ui/extra".to_string(),
        resolution: CachedResolution {
            resolved_path: "packages/ui/src/index.ts".to_string(),
            reducer_name: "Workspace".to_string(),
            is_external: false,
            external_package: String::new(),
            scope: CachedCacheScope::TopologyDependent,
        },
    };
    cache
        .write_manifest(
            &[],
            &FactCollectorRegistry::new().with_defaults().fingerprint(),
            ManifestWriteData {
                config_hash: config.content_hash(),
                resolutions: Some(vec![subpath_dropped_by_an_earlier_build]),
                graph_bytes: None,
                extension_index: None,
                topology_bytes: None,
                interner_strings: None,
                resolution_stamp: None,
            },
        )
        .expect("the manifest is written");
}
