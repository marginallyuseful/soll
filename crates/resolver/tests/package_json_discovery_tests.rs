use filescope_core::vfs::MemoryFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::package_json_discovery::PackageJsonWorkspaceDiscovery;
use std::path::{Path, PathBuf};

/// Helper to create a workspace with a root package.json containing
/// `"workspaces"` and zero or more sub-packages.
fn setup_npm_workspace(
    fs: &mut MemoryFs,
    root_pkg_json: &str,
    packages: &[(&str, &str)], // (relative_path, package_name)
) {
    fs.add_file("project/package.json", root_pkg_json);
    for (rel_path, pkg_name) in packages {
        fs.add_file(
            &format!("project/{}/package.json", rel_path),
            &format!(r#"{{ "name": "{}", "main": "src/index.ts" }}"#, pkg_name),
        );
    }
}

// ---- Array form ----

#[test]
fn package_json_discovery_array_form_single_pattern() {
    let mut fs = MemoryFs::new();
    setup_npm_workspace(
        &mut fs,
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
        &[("packages/ui", "@scope/ui")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    let pkg = topology.find_by_name("@scope/ui").unwrap();
    assert_eq!(pkg.name, "@scope/ui");
    assert_eq!(pkg.main_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn package_json_discovery_array_form_multiple_patterns() {
    let mut fs = MemoryFs::new();
    setup_npm_workspace(
        &mut fs,
        r#"{ "name": "root", "workspaces": ["packages/*", "apps/*"] }"#,
        &[("packages/ui", "@scope/ui"), ("apps/web", "@scope/web")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/ui").is_some());
    assert!(topology.find_by_name("@scope/web").is_some());
}

// ---- Yarn object form ----

#[test]
fn package_json_discovery_yarn_object_form() {
    let mut fs = MemoryFs::new();
    setup_npm_workspace(
        &mut fs,
        r#"{ "name": "root", "workspaces": { "packages": ["packages/*"] } }"#,
        &[("packages/utils", "@scope/utils")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/utils").is_some());
}

#[test]
fn package_json_discovery_yarn_object_form_multiple_patterns() {
    let mut fs = MemoryFs::new();
    setup_npm_workspace(
        &mut fs,
        r#"{ "name": "root", "workspaces": { "packages": ["packages/*", "apps/*"] } }"#,
        &[("packages/core", "@scope/core"), ("apps/api", "@scope/api")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/core").is_some());
    assert!(topology.find_by_name("@scope/api").is_some());
}

// ---- Error cases ----

#[test]
fn package_json_discovery_missing_file() {
    let mut fs = MemoryFs::new();
    fs.add_dir("project");
    // No package.json at all
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(Path::new("project"), &fs);
    assert!(result.is_err());
}

#[test]
fn package_json_discovery_no_workspaces_field() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "version": "1.0.0" }"#,
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(Path::new("project"), &fs);
    assert!(result.is_err());
}

#[test]
fn package_json_discovery_workspaces_wrong_type() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": 42 }"#,
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(Path::new("project"), &fs);
    assert!(result.is_err());
}

// ---- Edge cases ----

#[test]
fn package_json_discovery_empty_workspaces_array() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": [] }"#,
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert!(topology.is_empty());
}

#[test]
fn package_json_discovery_skips_dirs_without_package_json() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    );
    // One dir with package.json, one without.
    fs.add_file(
        "project/packages/a/package.json",
        r#"{ "name": "@scope/a" }"#,
    );
    fs.add_dir("project/packages/orphan");

    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/a").is_some());
}

#[test]
fn package_json_discovery_workspace_root_path() {
    let mut fs = MemoryFs::new();
    setup_npm_workspace(
        &mut fs,
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
        &[("packages/a", "a")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.root(), Path::new("project"));
}

#[test]
fn package_json_discovery_default_trait() {
    // Verify Default trait is implemented.
    let _discovery: PackageJsonWorkspaceDiscovery = Default::default();
}
