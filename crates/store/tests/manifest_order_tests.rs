use soll_store::git_cache::{GitCache, ManifestWriteData};
use soll_store::types::{
    CachedCacheScope, CachedResolution, ResolutionCacheEntry, ResolvedManifest,
    CACHE_SCHEMA_VERSION,
};
use tempfile::TempDir;

const COUNT: usize = 48;

fn run(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap()
        .status;
    assert!(status.success());
}

fn resolution(index: usize) -> ResolutionCacheEntry {
    ResolutionCacheEntry {
        key: format!("src\0./file-{index:03}"),
        resolution: CachedResolution {
            resolved_path: format!("src/file-{index:03}.ts"),
            reducer_name: "ExactMatch".to_owned(),
            is_external: false,
            external_package: String::new(),
            scope: CachedCacheScope::Core,
        },
    }
}

fn extension(index: usize) -> (String, String) {
    (
        format!("src/file-{index:03}"),
        format!("src/file-{index:03}.ts"),
    )
}

fn write_and_read(cache: &GitCache, indexes: &[usize]) -> ResolvedManifest {
    let fingerprint = [0xAA; 8];
    cache
        .write_manifest(
            &[("a.ts".to_owned(), [1; 8])],
            &fingerprint,
            ManifestWriteData {
                config_hash: 0,
                resolutions: Some(indexes.iter().copied().map(resolution).collect()),
                graph_bytes: None,
                extension_index: Some(indexes.iter().copied().map(extension).collect()),
                topology_bytes: None,
                interner_strings: None,
                resolution_stamp: None,
            },
        )
        .unwrap();
    cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fingerprint, 0)
        .unwrap()
}

fn repository() -> (TempDir, GitCache) {
    let dir = TempDir::new().unwrap();
    run(dir.path(), &["git", "init"]);
    std::fs::write(dir.path().join("a.ts"), "export const a = 1;").unwrap();
    run(dir.path(), &["git", "add", "."]);
    run(dir.path(), &["git", "commit", "-m", "init"]);
    let cache = GitCache::open(dir.path()).unwrap();
    (dir, cache)
}

#[test]
fn write_manifest_orders_the_resolutions_by_key() {
    let (_dir, cache) = repository();
    let backward: Vec<usize> = (0..COUNT).rev().collect();

    let manifest = write_and_read(&cache, &backward);

    let keys: Vec<String> = manifest
        .resolutions
        .unwrap()
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert!(keys == sorted, "the keys are not in sorted order");
}

#[test]
fn write_manifest_orders_the_extension_index_by_key() {
    let (_dir, cache) = repository();
    let backward: Vec<usize> = (0..COUNT).rev().collect();

    let manifest = write_and_read(&cache, &backward);

    let keys: Vec<String> = manifest
        .extension_index
        .unwrap()
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert!(keys == sorted, "the keys are not in sorted order");
}
