use filescope_core::vfs::OsFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_resolver::typescript::{resolve_workspace_package, resolve_workspace_specifier};
use std::fs;
use tempfile::tempdir;

/// Creates a temp-dir-backed topology with real files so that
/// `resolve_workspace_package()` existence checks pass.
fn make_topology_on_disk() -> (tempfile::TempDir, WorkspaceTopology) {
    let dir = tempdir().unwrap();
    let logger_dir = dir.path().join("libs/logger");
    fs::create_dir_all(logger_dir.join("src")).unwrap();
    fs::write(logger_dir.join("src/index.ts"), "export {}").unwrap();

    let env_dir = dir.path().join("libs/env-config");
    fs::create_dir_all(env_dir.join("src")).unwrap();
    fs::write(env_dir.join("src/index.ts"), "export {}").unwrap();

    let no_main_dir = dir.path().join("libs/no-main");
    fs::create_dir_all(&no_main_dir).unwrap();

    let packages = vec![
        WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: logger_dir,
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/env-config".to_string(),
            path: env_dir,
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/no-main".to_string(),
            path: no_main_dir,
            main_entry: None,
            source_entry: None,
        },
    ];
    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), packages);
    (dir, topology)
}

// -- resolve_workspace_specifier --

#[test]
fn workspace_protocol_resolve_specifier_found() {
    let (dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_specifier("@scope/logger", &topology);
    assert_eq!(result, Some(dir.path().join("libs/logger")));
}

#[test]
fn workspace_protocol_resolve_specifier_not_found() {
    let (_dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_specifier("@scope/nonexistent", &topology);
    assert_eq!(result, None);
}

// -- resolve_workspace_package --

#[test]
fn workspace_protocol_resolve_package_with_main() {
    let (dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_package("@scope/logger", &topology, &OsFs);
    assert_eq!(result, Some(dir.path().join("libs/logger/src/index.ts")));
}

#[test]
fn workspace_protocol_resolve_package_env_config() {
    let (dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_package("@scope/env-config", &topology, &OsFs);
    assert_eq!(
        result,
        Some(dir.path().join("libs/env-config/src/index.ts"))
    );
}

#[test]
fn workspace_protocol_resolve_package_no_main() {
    let (dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_package("@scope/no-main", &topology, &OsFs);
    // Without a main entry, returns the package directory itself.
    assert_eq!(result, Some(dir.path().join("libs/no-main")));
}

#[test]
fn workspace_protocol_resolve_package_not_found() {
    let (_dir, topology) = make_topology_on_disk();
    let result = resolve_workspace_package("@scope/nonexistent", &topology, &OsFs);
    assert_eq!(result, None);
}

#[test]
fn workspace_protocol_resolve_package_external() {
    let (_dir, topology) = make_topology_on_disk();
    // Third-party packages are not in the topology.
    let result = resolve_workspace_package("zod", &topology, &OsFs);
    assert_eq!(result, None);
}

// -- DAR-001: Path normalization in resolve_workspace_package --

#[test]
fn workspace_protocol_source_entry_dot_slash_prefix_stripped() {
    // source_entry with "./" prefix should resolve to a clean path (no "./" in the middle).
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(pkg_dir.join("src/index.ts"), "export {}").unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("./dist/index.cjs".to_string()),
        source_entry: Some("./src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &OsFs).unwrap();
    // Path must NOT contain "./" — should be <pkg_dir>/src/index.ts, not <pkg_dir>/./src/index.ts
    assert_eq!(result, pkg_dir.join("src/index.ts"));
    assert!(
        !result.to_string_lossy().contains("/./"),
        "resolved path should not contain '/./' but got: {}",
        result.display()
    );
}

#[test]
fn workspace_protocol_main_entry_dot_slash_prefix_stripped() {
    // When source_entry is None, main_entry with "./" prefix should also be normalized.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("dist")).unwrap();
    fs::write(pkg_dir.join("dist/index.cjs"), "module.exports = {}").unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("./dist/index.cjs".to_string()),
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &OsFs).unwrap();
    assert_eq!(result, pkg_dir.join("dist/index.cjs"));
    assert!(
        !result.to_string_lossy().contains("/./"),
        "resolved path should not contain '/./' but got: {}",
        result.display()
    );
}

#[test]
fn workspace_protocol_entry_without_dot_slash_unchanged() {
    // Entries without "./" prefix should work identically to before.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/pkg");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(pkg_dir.join("src/index.ts"), "export {}").unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@scope/pkg".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@scope/pkg", &topology, &OsFs).unwrap();
    assert_eq!(result, pkg_dir.join("src/index.ts"));
}

#[test]
fn workspace_protocol_nonexistent_source_entry_falls_back_to_main() {
    // When source_entry points to a file that doesn't exist, fall back to main_entry.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("dist")).unwrap();
    fs::write(pkg_dir.join("dist/index.cjs"), "module.exports = {}").unwrap();
    // Note: src/index.ts does NOT exist on disk.

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &OsFs).unwrap();
    // source_entry doesn't exist -> falls back to main_entry
    assert_eq!(result, pkg_dir.join("dist/index.cjs"));
}

#[test]
fn workspace_protocol_nonexistent_source_and_main_falls_back_to_dir() {
    // When both source_entry and main_entry point to non-existent files,
    // fall back to the package directory.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(&pkg_dir).unwrap();
    // Neither src/index.ts nor dist/index.cjs exist.

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &OsFs).unwrap();
    // Both entries missing -> falls back to package directory
    assert_eq!(result, pkg_dir);
}
