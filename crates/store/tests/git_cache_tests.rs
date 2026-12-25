use soll_store::git_cache::GitCache;
use soll_store::manifest::write_manifest;
use soll_store::traits::BlobCache;
use soll_store::types::{
    CachedFileCategory, CachedFileFact, CachedLanguage, Manifest, CACHE_SCHEMA_VERSION,
};
use tempfile::TempDir;

fn run(dir: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        // Force-disable commit signing: these are disposable fixture repos, and
        // a developer machine with `commit.gpgsign = true` (e.g. SSH signing via
        // 1Password) would otherwise hang every `git commit` here waiting for
        // out-of-band signer approval, well past nextest's default slow-test
        // threshold.
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn make_fact(path: &str, content_hash: [u8; 8], fingerprint: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: path.to_string(),
        content_hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: fingerprint,
    }
}

#[test]
fn open_creates_directory_structure() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    run(root, &["git", "commit", "--allow-empty", "-m", "init"]);
    let _cache = GitCache::open(root).unwrap();
    assert!(root.join(".git").join("soll").join("manifests").is_dir());
}

#[test]
fn write_and_resolve_manifest_exact_hit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    let entries = vec![("a.ts".to_string(), [0x01; 8])];
    cache.put(&make_fact("a.ts", [0x01; 8], fp));
    cache.flush().unwrap();
    cache
        .write_manifest(
            &entries,
            &fp,
            soll_store::git_cache::ManifestWriteData {
                config_hash: 0,
                resolutions: None,
                graph_bytes: None,
                extension_index: None,
                topology_bytes: None,
                interner_strings: None,
                resolution_stamp: None,
            },
        )
        .unwrap();

    let resolved = cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .unwrap();
    assert!(resolved.changed_since.is_none());
    assert_eq!(resolved.entries.len(), 1);
}

#[test]
fn resolve_manifest_ancestor_hit() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    cache.put(&make_fact("a.ts", [0x01; 8], fp));
    cache.flush().unwrap();
    cache
        .write_manifest(
            &[("a.ts".to_string(), [0x01; 8])],
            &fp,
            soll_store::git_cache::ManifestWriteData {
                config_hash: 0,
                resolutions: None,
                graph_bytes: None,
                extension_index: None,
                topology_bytes: None,
                interner_strings: None,
                resolution_stamp: None,
            },
        )
        .unwrap();

    // Drop first cache before re-opening so the next `GitCache::open`
    // sees the latest manifest layout on disk.
    drop(cache);

    std::fs::write(root.join("b.ts"), "export const b = 2;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c2"]);

    // Re-open to pick up new HEAD.
    let cache = GitCache::open(root).unwrap();
    let resolved = cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .unwrap();
    assert!(resolved.changed_since.is_some());
    let changed = resolved.changed_since.unwrap();
    assert!(changed.contains(&"b.ts".to_string()));
}

fn write_manifest_of_schema_version_for_head(
    cache: &GitCache,
    fp: [u8; 8],
    schema_version: u32,
    graph_bytes: Option<Vec<u8>>,
) {
    let head = cache.odb().resolve_ref("HEAD").unwrap();
    let manifest = Manifest {
        schema_version,
        collector_fingerprint: fp,
        config_hash: 0,
        entries: vec![("a.ts".to_string(), [0x01; 8])],
        resolutions: None,
        graph_bytes,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    write_manifest(cache.manifests_dir(), &head, &manifest).unwrap();
}

fn write_manifest_of_schema_version_8_for_head(cache: &GitCache, fp: [u8; 8]) {
    write_manifest_of_schema_version_for_head(cache, fp, 8, None);
}

fn write_manifest_with_graph_of_schema_version_9_for_head(cache: &GitCache, fp: [u8; 8]) {
    write_manifest_of_schema_version_for_head(cache, fp, 9, Some(vec![1, 2, 3]));
}

fn write_manifest_with_graph_of_schema_version_12_for_head(cache: &GitCache, fp: [u8; 8]) {
    write_manifest_of_schema_version_for_head(cache, fp, 12, Some(vec![1, 2, 3]));
}

#[test]
fn resolve_manifest_rejects_an_exact_manifest_of_schema_version_8() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_of_schema_version_8_for_head(&cache, fp);

    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_rejects_an_ancestor_manifest_of_schema_version_8() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_of_schema_version_8_for_head(&cache, fp);
    drop(cache);

    std::fs::write(root.join("b.ts"), "export const b = 2;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c2"]);

    let cache = GitCache::open(root).unwrap();
    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_rejects_an_exact_manifest_of_schema_version_9() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_with_graph_of_schema_version_9_for_head(&cache, fp);

    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_rejects_an_ancestor_manifest_of_schema_version_9() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_with_graph_of_schema_version_9_for_head(&cache, fp);
    drop(cache);

    std::fs::write(root.join("b.ts"), "export const b = 2;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c2"]);

    let cache = GitCache::open(root).unwrap();
    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_no_manifest_returns_none() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    run(root, &["git", "commit", "--allow-empty", "-m", "init"]);
    let cache = GitCache::open(root).unwrap();
    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &[0; 8], 0)
        .is_none());
}

#[test]
fn is_tree_clean_on_clean_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);
    let cache = GitCache::open(root).unwrap();
    assert!(cache.is_tree_clean());
}

#[test]
fn is_tree_clean_on_dirty_repo() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);
    std::fs::write(root.join("a.ts"), "modified").unwrap();
    run(root, &["git", "add", "."]);
    let cache = GitCache::open(root).unwrap();
    assert!(!cache.is_tree_clean());
}

#[test]
fn is_tree_clean_after_a_commit_that_touches_a_nested_file() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::create_dir_all(root.join("src/deep")).unwrap();
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    std::fs::write(root.join("src/deep/b.ts"), "one").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);
    std::fs::write(root.join("src/deep/b.ts"), "two").unwrap();
    run(root, &["git", "commit", "-a", "-m", "edit"]);
    let cache = GitCache::open(root).unwrap();
    assert!(cache.is_tree_clean());
}

#[test]
fn is_tree_clean_is_false_after_staging_a_new_file() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "hello").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);
    std::fs::write(root.join("c.ts"), "new").unwrap();
    run(root, &["git", "add", "c.ts"]);
    let cache = GitCache::open(root).unwrap();
    assert!(!cache.is_tree_clean());
}

#[test]
fn is_tree_clean_is_false_after_staging_a_deletion_below_a_directory() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.ts"), "hello").unwrap();
    std::fs::write(root.join("src/b.ts"), "world").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "init"]);
    run(root, &["git", "rm", "-q", "--cached", "src/b.ts"]);
    let cache = GitCache::open(root).unwrap();
    assert!(!cache.is_tree_clean());
}

#[test]
fn resolve_manifest_rejects_an_exact_manifest_of_schema_version_12() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_with_graph_of_schema_version_12_for_head(&cache, fp);

    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_rejects_an_ancestor_manifest_of_schema_version_12() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_with_graph_of_schema_version_12_for_head(&cache, fp);
    drop(cache);

    std::fs::write(root.join("b.ts"), "export const b = 2;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c2"]);

    let cache = GitCache::open(root).unwrap();
    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}

#[test]
fn resolve_manifest_rejects_an_exact_manifest_of_schema_version_21() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    run(root, &["git", "init"]);
    std::fs::write(root.join("a.ts"), "export const a = 1;").unwrap();
    run(root, &["git", "add", "."]);
    run(root, &["git", "commit", "-m", "c1"]);

    let fp = [0xAA; 8];
    let cache = GitCache::open(root).unwrap();
    write_manifest_of_schema_version_for_head(&cache, fp, 21, Some(vec![1, 2, 3]));

    assert!(cache
        .resolve_manifest(100, CACHE_SCHEMA_VERSION, &fp, 0)
        .is_none());
}
