use filescope_core::vfs::MemoryFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::composite_discovery::{discover_topology, CompositeWorkspaceDiscovery};
use std::path::Path;

// ---- pnpm-only directory ----

#[test]
fn composite_discovery_pnpm_workspace() {
    let mut fs = MemoryFs::new();
    // Set up pnpm workspace
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'packages/*'");
    fs.add_file(
        "project/packages/core/package.json",
        r#"{ "name": "@scope/core", "main": "src/index.ts" }"#,
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/core").is_some());
}

// ---- npm-only directory (package.json workspaces) ----

#[test]
fn composite_discovery_npm_workspace() {
    let mut fs = MemoryFs::new();
    // Set up npm workspace (no pnpm-workspace.yaml)
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    );
    fs.add_file(
        "project/packages/ui/package.json",
        r#"{ "name": "@scope/ui", "main": "src/index.ts" }"#,
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/ui").is_some());
}

// ---- Both present — pnpm wins ----

#[test]
fn composite_discovery_pnpm_takes_priority_over_npm() {
    let mut fs = MemoryFs::new();
    // Set up both pnpm-workspace.yaml and package.json workspaces
    fs.add_file(
        "project/pnpm-workspace.yaml",
        "packages:\n  - 'pnpm-pkgs/*'",
    );
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": ["npm-pkgs/*"] }"#,
    );

    // pnpm package
    fs.add_file(
        "project/pnpm-pkgs/a/package.json",
        r#"{ "name": "pnpm-a" }"#,
    );

    // npm package (should NOT be discovered since pnpm takes priority)
    fs.add_file("project/npm-pkgs/b/package.json", r#"{ "name": "npm-b" }"#);

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    // Only pnpm packages should be found
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("pnpm-a").is_some());
    assert!(topology.find_by_name("npm-b").is_none());
}

// ---- Neither present — empty topology ----

#[test]
fn composite_discovery_empty_dir_returns_empty_topology() {
    let mut fs = MemoryFs::new();
    fs.add_dir("project");
    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert!(topology.is_empty());
    assert_eq!(topology.root(), Path::new("project"));
}

// ---- package.json without workspaces field — empty topology ----

#[test]
fn composite_discovery_package_json_without_workspaces_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "version": "1.0.0" }"#,
    );

    let discovery = CompositeWorkspaceDiscovery::default();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert!(topology.is_empty());
}

// ---- Default trait ----

#[test]
fn composite_discovery_default_trait() {
    let _discovery: CompositeWorkspaceDiscovery = Default::default();
}

// ---- discover_topology free function ----

/// Verifies that `discover_topology` on an empty directory returns an empty topology
/// rather than returning an error or panicking.
#[test]
fn composite_discovery_discover_topology_empty_dir_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_dir("project");
    let topology = discover_topology(Path::new("project"), &fs);
    assert!(topology.is_empty());
    assert_eq!(topology.root(), Path::new("project"));
}

/// Verifies that `discover_topology` discovers packages from a package.json workspace.
#[test]
fn composite_discovery_discover_topology_finds_packages() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    );
    fs.add_file(
        "project/packages/core/package.json",
        r#"{ "name": "@scope/core", "main": "src/index.ts" }"#,
    );
    let topology = discover_topology(Path::new("project"), &fs);
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/core").is_some());
}

/// Verifies that `discover_topology` never panics or errors even when the filesystem
/// is in an invalid/empty state (no files at all, not even a root directory).
#[test]
fn composite_discovery_discover_topology_never_errors_on_invalid_state() {
    // Empty MemoryFs with no files or dirs — simulates a broken/inaccessible root.
    let fs = MemoryFs::new();
    // Must not panic, must return an empty topology.
    let topology = discover_topology(Path::new("nonexistent"), &fs);
    assert!(topology.is_empty());
}
