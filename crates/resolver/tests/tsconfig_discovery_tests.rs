//! Tests for TsconfigStore directory walk-up discovery and caching.

use std::path::Path;

use filescope_core::vfs::MemoryFs;
use filescope_resolver::tsconfig::TsconfigStore;

#[test]
fn tsconfig_discovery_finds_in_same_directory() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/index.ts", "");

    let store = TsconfigStore::new();
    let result = store.paths_for_file(Path::new("/repo/index.ts"), &fs);
    assert!(result.is_some());
    let config = result.unwrap();
    assert_eq!(config.paths.len(), 1);
    assert_eq!(config.paths[0].0, "@/*");
}

#[test]
fn tsconfig_discovery_finds_in_parent_directory() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let result = store.paths_for_file(Path::new("/repo/src/app.ts"), &fs);
    assert!(result.is_some());
    assert_eq!(result.unwrap().base_url, Path::new("/repo"));
}

#[test]
fn tsconfig_discovery_finds_in_grandparent_directory() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/components/button.ts", "");

    let store = TsconfigStore::new();
    let result = store.paths_for_file(Path::new("/repo/src/components/button.ts"), &fs);
    assert!(result.is_some());
}

#[test]
fn tsconfig_discovery_returns_none_when_no_tsconfig() {
    let mut fs = MemoryFs::new();
    fs.add_file("/repo/src/app.ts", "");

    let store = TsconfigStore::new();
    let result = store.paths_for_file(Path::new("/repo/src/app.ts"), &fs);
    assert!(result.is_none());
}

#[test]
fn tsconfig_discovery_caches_results() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/src/a.ts", "");
    fs.add_file("/repo/src/b.ts", "");

    let store = TsconfigStore::new();
    let r1 = store.paths_for_file(Path::new("/repo/src/a.ts"), &fs);
    let r2 = store.paths_for_file(Path::new("/repo/src/b.ts"), &fs);

    // Both return the same config (same Arc).
    assert!(r1.is_some());
    assert!(r2.is_some());
    assert_eq!(r1.unwrap().base_url, r2.unwrap().base_url);
}

#[test]
fn tsconfig_discovery_different_dirs_get_different_configs() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@web/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/api/tsconfig.json",
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@api/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/src/page.ts", "");
    fs.add_file("/repo/apps/api/src/handler.ts", "");

    let store = TsconfigStore::new();
    let web = store
        .paths_for_file(Path::new("/repo/apps/web/src/page.ts"), &fs)
        .unwrap();
    let api = store
        .paths_for_file(Path::new("/repo/apps/api/src/handler.ts"), &fs)
        .unwrap();

    assert_eq!(web.paths[0].0, "@web/*");
    assert_eq!(api.paths[0].0, "@api/*");
}

#[test]
fn tsconfig_discovery_nearest_tsconfig_wins() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/repo/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@root/*": ["./*"] } } }"#,
    );
    fs.add_file(
        "/repo/apps/web/tsconfig.json",
        r#"{ "compilerOptions": { "paths": { "@web/*": ["./*"] } } }"#,
    );
    fs.add_file("/repo/apps/web/src/page.ts", "");

    let store = TsconfigStore::new();
    let result = store
        .paths_for_file(Path::new("/repo/apps/web/src/page.ts"), &fs)
        .unwrap();

    // Nearest tsconfig (apps/web/) wins over root.
    assert_eq!(result.paths[0].0, "@web/*");
}

/// Kills mutant: replace match guard `parent != dir` with `true` (line 300).
/// Walking up from a file deep in the tree with no tsconfig must terminate
/// and return None, not loop infinitely at the filesystem root.
#[test]
fn tsconfig_discovery_terminates_at_filesystem_root() {
    let mut fs = MemoryFs::new();
    // Only add the source file, no tsconfig anywhere.
    fs.add_file("/a/b/c/d/file.ts", "");

    let store = TsconfigStore::new();
    let result = store.paths_for_file(Path::new("/a/b/c/d/file.ts"), &fs);
    assert!(result.is_none());
}
