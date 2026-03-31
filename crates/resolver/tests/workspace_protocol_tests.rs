use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_resolver::typescript::{resolve_workspace_package, resolve_workspace_specifier};
use std::path::PathBuf;

/// Creates an in-memory topology with virtual files so that
/// `resolve_workspace_package()` existence checks pass.
fn make_topology(fs: &mut MemoryFs) -> WorkspaceTopology {
    fs.add_file("project/libs/logger/src/index.ts", "export {}");
    fs.add_file("project/libs/env-config/src/index.ts", "export {}");
    fs.add_dir("project/libs/no-main");

    let packages = vec![
        WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: PathBuf::from("project/libs/logger"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/env-config".to_string(),
            path: PathBuf::from("project/libs/env-config"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/no-main".to_string(),
            path: PathBuf::from("project/libs/no-main"),
            main_entry: None,
            source_entry: None,
        },
    ];
    WorkspaceTopology::new(PathBuf::from("project"), packages)
}

// -- resolve_workspace_specifier --

#[test]
fn workspace_protocol_resolve_specifier_found() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_specifier("@scope/logger", &topology);
    assert_eq!(result, Some(PathBuf::from("project/libs/logger")));
}

#[test]
fn workspace_protocol_resolve_specifier_not_found() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_specifier("@scope/nonexistent", &topology);
    assert_eq!(result, None);
}

// -- resolve_workspace_package --

#[test]
fn workspace_protocol_resolve_package_with_main() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_package("@scope/logger", &topology, &fs);
    assert_eq!(
        result,
        Some(PathBuf::from("project/libs/logger/src/index.ts"))
    );
}

#[test]
fn workspace_protocol_resolve_package_env_config() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_package("@scope/env-config", &topology, &fs);
    assert_eq!(
        result,
        Some(PathBuf::from("project/libs/env-config/src/index.ts"))
    );
}

#[test]
fn workspace_protocol_resolve_package_no_main() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_package("@scope/no-main", &topology, &fs);
    // Without a main entry, returns the package directory itself.
    assert_eq!(result, Some(PathBuf::from("project/libs/no-main")));
}

#[test]
fn workspace_protocol_resolve_package_not_found() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    let result = resolve_workspace_package("@scope/nonexistent", &topology, &fs);
    assert_eq!(result, None);
}

#[test]
fn workspace_protocol_resolve_package_external() {
    let mut fs = MemoryFs::new();
    let topology = make_topology(&mut fs);
    // Third-party packages are not in the topology.
    let result = resolve_workspace_package("zod", &topology, &fs);
    assert_eq!(result, None);
}

// -- DAR-001: Path normalization in resolve_workspace_package --

#[test]
fn workspace_protocol_source_entry_dot_slash_prefix_stripped() {
    // source_entry with "./" prefix should resolve to a clean path (no "./" in the middle).
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/server/src/index.ts", "export {}");

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("./dist/index.cjs".to_string()),
        source_entry: Some("./src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs).unwrap();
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
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/packages/server/dist/index.cjs",
        "module.exports = {}",
    );

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("./dist/index.cjs".to_string()),
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs).unwrap();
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
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/pkg/src/index.ts", "export {}");

    let pkg_dir = PathBuf::from("project/packages/pkg");
    let packages = vec![WorkspacePackage {
        name: "@scope/pkg".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@scope/pkg", &topology, &fs).unwrap();
    assert_eq!(result, pkg_dir.join("src/index.ts"));
}

#[test]
fn workspace_protocol_nonexistent_source_entry_falls_back_to_main() {
    // When source_entry points to a file that doesn't exist, fall back to main_entry.
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/packages/server/dist/index.cjs",
        "module.exports = {}",
    );
    // Note: src/index.ts does NOT exist in the MemoryFs.

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs).unwrap();
    // source_entry doesn't exist -> falls back to main_entry
    assert_eq!(result, pkg_dir.join("dist/index.cjs"));
}

#[test]
fn workspace_protocol_nonexistent_source_and_main_falls_back_to_dir() {
    // When both source_entry and main_entry point to non-existent files,
    // fall back to the package directory.
    let mut fs = MemoryFs::new();
    fs.add_dir("project/packages/server");
    // Neither src/index.ts nor dist/index.cjs exist.

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs).unwrap();
    // Both entries missing -> falls back to package directory
    assert_eq!(result, pkg_dir);
}
