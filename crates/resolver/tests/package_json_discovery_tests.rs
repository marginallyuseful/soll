use filescope_core::vfs::OsFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::package_json_discovery::PackageJsonWorkspaceDiscovery;
use std::fs;
use tempfile::tempdir;

/// Helper to create a workspace with a root package.json containing
/// `"workspaces"` and zero or more sub-packages.
fn setup_npm_workspace(
    root: &std::path::Path,
    root_pkg_json: &str,
    packages: &[(&str, &str)], // (relative_path, package_name)
) {
    fs::write(root.join("package.json"), root_pkg_json).unwrap();
    for (rel_path, pkg_name) in packages {
        let pkg_dir = root.join(rel_path);
        fs::create_dir_all(&pkg_dir).unwrap();
        fs::write(
            pkg_dir.join("package.json"),
            format!(r#"{{ "name": "{}", "main": "src/index.ts" }}"#, pkg_name),
        )
        .unwrap();
    }
}

// ---- Array form ----

#[test]
fn package_json_discovery_array_form_single_pattern() {
    let dir = tempdir().unwrap();
    setup_npm_workspace(
        dir.path(),
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
        &[("packages/ui", "@scope/ui")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    let pkg = topology.find_by_name("@scope/ui").unwrap();
    assert_eq!(pkg.name, "@scope/ui");
    assert_eq!(pkg.main_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn package_json_discovery_array_form_multiple_patterns() {
    let dir = tempdir().unwrap();
    setup_npm_workspace(
        dir.path(),
        r#"{ "name": "root", "workspaces": ["packages/*", "apps/*"] }"#,
        &[("packages/ui", "@scope/ui"), ("apps/web", "@scope/web")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/ui").is_some());
    assert!(topology.find_by_name("@scope/web").is_some());
}

// ---- Yarn object form ----

#[test]
fn package_json_discovery_yarn_object_form() {
    let dir = tempdir().unwrap();
    setup_npm_workspace(
        dir.path(),
        r#"{ "name": "root", "workspaces": { "packages": ["packages/*"] } }"#,
        &[("packages/utils", "@scope/utils")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/utils").is_some());
}

#[test]
fn package_json_discovery_yarn_object_form_multiple_patterns() {
    let dir = tempdir().unwrap();
    setup_npm_workspace(
        dir.path(),
        r#"{ "name": "root", "workspaces": { "packages": ["packages/*", "apps/*"] } }"#,
        &[("packages/core", "@scope/core"), ("apps/api", "@scope/api")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/core").is_some());
    assert!(topology.find_by_name("@scope/api").is_some());
}

// ---- Error cases ----

#[test]
fn package_json_discovery_missing_file() {
    let dir = tempdir().unwrap();
    // No package.json at all
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(dir.path(), &OsFs);
    assert!(result.is_err());
}

#[test]
fn package_json_discovery_no_workspaces_field() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "version": "1.0.0" }"#,
    )
    .unwrap();
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(dir.path(), &OsFs);
    assert!(result.is_err());
}

#[test]
fn package_json_discovery_workspaces_wrong_type() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "workspaces": 42 }"#,
    )
    .unwrap();
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let result = discovery.discover(dir.path(), &OsFs);
    assert!(result.is_err());
}

// ---- Edge cases ----

#[test]
fn package_json_discovery_empty_workspaces_array() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "workspaces": [] }"#,
    )
    .unwrap();
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert!(topology.is_empty());
}

#[test]
fn package_json_discovery_skips_dirs_without_package_json() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
    )
    .unwrap();
    // One dir with package.json, one without.
    let with_pkg = dir.path().join("packages/a");
    fs::create_dir_all(&with_pkg).unwrap();
    fs::write(with_pkg.join("package.json"), r#"{ "name": "@scope/a" }"#).unwrap();
    let without_pkg = dir.path().join("packages/orphan");
    fs::create_dir_all(&without_pkg).unwrap();

    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/a").is_some());
}

#[test]
fn package_json_discovery_workspace_root_path() {
    let dir = tempdir().unwrap();
    setup_npm_workspace(
        dir.path(),
        r#"{ "name": "root", "workspaces": ["packages/*"] }"#,
        &[("packages/a", "a")],
    );
    let discovery = PackageJsonWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.root(), dir.path());
}

#[test]
fn package_json_discovery_default_trait() {
    // Verify Default trait is implemented.
    let _discovery: PackageJsonWorkspaceDiscovery = Default::default();
}
