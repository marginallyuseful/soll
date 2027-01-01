use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use soll_core::config::SollConfig;
use soll_core::OsFs;
use soll_facts::collection::{effective_fingerprint, FACTS_EXTRACTION_VERSION};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;
use soll_store::git_cache::GitCache;
use soll_store::types::{ResolvedManifest, CACHE_SCHEMA_VERSION};

const PREVIOUS_EXTRACTION_VERSION: u32 = 43;
const UNRELEASED_EXTRACTION_VERSION: u32 = 44;
const SECOND_UNRELEASED_EXTRACTION_VERSION: u32 = 45;
const THIRD_UNRELEASED_EXTRACTION_VERSION: u32 = 46;
const PINNED_EXTRACTION_VERSION: u32 = 50;
const MAIN_EXTRACTION_VERSION: u32 = 49;
const IMPORTER: &str = "apps/web/src/main.ts";

const FILES: [(&str, &str); 5] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*", "packages/*"] }"#,
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        IMPORTER,
        "import { type Extra } from \"@acme/ui/extra\";\nexport const extra: Extra = 1;\n",
    ),
    (
        "packages/ui/package.json",
        r#"{
            "name": "@acme/ui",
            "main": "src/index.ts",
            "exports": { ".": "./src/index.ts", "./extra": "./src/extra.ts" }
        }"#,
    ),
    ("packages/ui/src/extra.ts", "export type Extra = number;\n"),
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

fn repository() -> tempfile::TempDir {
    let repository = tempfile::TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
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

fn config_without_source_versioning() -> SollConfig {
    let mut config = SollConfig::default();
    config.cache.source_versioned = false;
    config
}

fn manifest_config_hash_of(version: u32, config: &SollConfig) -> u64 {
    let mut input = config.content_hash().to_le_bytes().to_vec();
    input.extend_from_slice(&version.to_le_bytes());
    xxhash_rust::xxh3::xxh3_64(&input)
}

fn build_and_write_the_manifest(root: &Path, config: SollConfig) {
    let cache = GitCache::open(root).expect("the repository has a cache");
    CachedGraphBuilder::new(root, config)
        .with_git_cache(Arc::new(cache))
        .build(&OsFs, &mut ReducerCache::new())
        .expect("the graph builds");
}

fn manifest_under_version(root: &Path, version: u32) -> Option<ResolvedManifest> {
    let config = config_without_source_versioning();
    let fingerprint = effective_fingerprint(
        &FactCollectorRegistry::new().with_defaults().fingerprint(),
        None,
    );
    GitCache::open(root)
        .expect("the repository has a cache")
        .resolve_manifest(
            100,
            CACHE_SCHEMA_VERSION,
            &fingerprint,
            manifest_config_hash_of(version, &config),
        )
}

#[test]
fn a_cache_of_the_version_before_is_not_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, PREVIOUS_EXTRACTION_VERSION);

    assert!(found.is_none());
}

#[test]
fn a_cache_of_an_unreleased_version_is_not_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, UNRELEASED_EXTRACTION_VERSION);

    assert!(found.is_none());
}

#[test]
fn a_cache_of_the_second_unreleased_version_is_not_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, SECOND_UNRELEASED_EXTRACTION_VERSION);

    assert!(found.is_none());
}

#[test]
fn a_cache_of_the_third_unreleased_version_is_not_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, THIRD_UNRELEASED_EXTRACTION_VERSION);

    assert!(found.is_none());
}

#[test]
fn extraction_version_cache_of_the_current_version_is_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, FACTS_EXTRACTION_VERSION);

    assert!(found.is_some());
}

#[test]
fn the_extraction_version_matches_the_pin() {
    assert_eq!(FACTS_EXTRACTION_VERSION, PINNED_EXTRACTION_VERSION);
}

#[test]
fn a_cache_of_the_version_of_main_is_not_read() {
    let repository = repository();
    let root = repository.path().canonicalize().expect("the path resolves");
    build_and_write_the_manifest(&root, config_without_source_versioning());

    let found = manifest_under_version(&root, MAIN_EXTRACTION_VERSION);

    assert!(found.is_none());
}
