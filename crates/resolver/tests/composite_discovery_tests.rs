use filescope_core::vfs::OsFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::composite_discovery::CompositeWorkspaceDiscovery;
use std::fs;
use tempfile::tempdir;

// ---- pnpm-only directory ----

#[test]
fn composite_discovery_pnpm_workspace() {
    let dir = tempdir().unwrap();
    // Set up pnpm workspace
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("packages/core");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@scope/core", "main": "src/index.ts" }"#,
    )
    .unwrap();

    let discovery = CompositeWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/core").is_some());
}

// ---- npm-only directory (package.json workspaces) ----

#[test]
fn composite_discovery_npm_workspace() {
    let dir = tempdir().unwrap();
    // Set up npm workspace (no pnpm-workspace.yaml)
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    )
    .unwrap();
    let pkg_dir = dir.path().join("packages/ui");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@scope/ui", "main": "src/index.ts" }"#,
    )
    .unwrap();

    let discovery = CompositeWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/ui").is_some());
}

// ---- Both present — pnpm wins ----

#[test]
fn composite_discovery_pnpm_takes_priority_over_npm() {
    let dir = tempdir().unwrap();
    // Set up both pnpm-workspace.yaml and package.json workspaces
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'pnpm-pkgs/*'",
    )
    .unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "workspaces": ["npm-pkgs/*"] }"#,
    )
    .unwrap();

    // pnpm package
    let pnpm_pkg = dir.path().join("pnpm-pkgs/a");
    fs::create_dir_all(&pnpm_pkg).unwrap();
    fs::write(pnpm_pkg.join("package.json"), r#"{ "name": "pnpm-a" }"#).unwrap();

    // npm package (should NOT be discovered since pnpm takes priority)
    let npm_pkg = dir.path().join("npm-pkgs/b");
    fs::create_dir_all(&npm_pkg).unwrap();
    fs::write(npm_pkg.join("package.json"), r#"{ "name": "npm-b" }"#).unwrap();

    let discovery = CompositeWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    // Only pnpm packages should be found
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("pnpm-a").is_some());
    assert!(topology.find_by_name("npm-b").is_none());
}

// ---- Neither present — empty topology ----

#[test]
fn composite_discovery_empty_dir_returns_empty_topology() {
    let dir = tempdir().unwrap();
    let discovery = CompositeWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert!(topology.is_empty());
    assert_eq!(topology.root(), dir.path());
}

// ---- package.json without workspaces field — empty topology ----

#[test]
fn composite_discovery_package_json_without_workspaces_returns_empty() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "version": "1.0.0" }"#,
    )
    .unwrap();

    let discovery = CompositeWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert!(topology.is_empty());
}

// ---- Default trait ----

#[test]
fn composite_discovery_default_trait() {
    let _discovery: CompositeWorkspaceDiscovery = Default::default();
}
