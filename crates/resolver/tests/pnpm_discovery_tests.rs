use filescope_core::vfs::OsFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use std::fs;
use tempfile::tempdir;

/// Helper to create a minimal pnpm workspace.
fn setup_workspace(
    root: &std::path::Path,
    yaml: &str,
    packages: &[(&str, &str)], // (relative_path, package_name)
) {
    fs::write(root.join("pnpm-workspace.yaml"), yaml).unwrap();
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

#[test]
fn pnpm_discovery_single_package() {
    let dir = tempdir().unwrap();
    setup_workspace(
        dir.path(),
        "packages:\n  - 'libs/*'",
        &[("libs/logger", "@scope/logger")],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    let pkg = topology.find_by_name("@scope/logger").unwrap();
    assert_eq!(pkg.name, "@scope/logger");
    assert_eq!(pkg.main_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn pnpm_discovery_multiple_patterns() {
    let dir = tempdir().unwrap();
    setup_workspace(
        dir.path(),
        "packages:\n  - 'libs/*'\n  - 'apps/*'",
        &[("libs/logger", "@scope/logger"), ("apps/web", "@scope/web")],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/logger").is_some());
    assert!(topology.find_by_name("@scope/web").is_some());
}

#[test]
fn pnpm_discovery_nested_patterns() {
    let dir = tempdir().unwrap();
    setup_workspace(
        dir.path(),
        "packages:\n  - 'packages/**'",
        &[
            ("packages/core", "@scope/core"),
            ("packages/ui/button", "@scope/button"),
        ],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/core").is_some());
    assert!(topology.find_by_name("@scope/button").is_some());
}

#[test]
fn pnpm_discovery_no_yaml_file() {
    let dir = tempdir().unwrap();
    let discovery = PnpmWorkspaceDiscovery::new();
    let result = discovery.discover(dir.path(), &OsFs);
    assert!(result.is_err());
}

#[test]
fn pnpm_discovery_empty_packages() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("pnpm-workspace.yaml"), "packages: []").unwrap();
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert!(topology.is_empty());
}

#[test]
fn pnpm_discovery_skips_dirs_without_package_json() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    // Create one dir with package.json and one without.
    let with_pkg = dir.path().join("libs/logger");
    fs::create_dir_all(&with_pkg).unwrap();
    fs::write(
        with_pkg.join("package.json"),
        r#"{ "name": "@scope/logger" }"#,
    )
    .unwrap();
    let without_pkg = dir.path().join("libs/orphan");
    fs::create_dir_all(&without_pkg).unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/logger").is_some());
}

#[test]
fn pnpm_discovery_workspace_root_path() {
    let dir = tempdir().unwrap();
    setup_workspace(dir.path(), "packages:\n  - 'libs/*'", &[("libs/a", "a")]);
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.root(), dir.path());
}

#[test]
fn pnpm_discovery_package_without_name() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/unnamed");
    fs::create_dir_all(&pkg_dir).unwrap();
    // Package.json without a name field.
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "main": "src/index.ts" }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    // Packages without names are skipped since they can't be looked up.
    assert!(topology.is_empty());
}

#[test]
fn pnpm_discovery_target_repo_structure() {
    // Simulates the target repo structure from the brief.
    let dir = tempdir().unwrap();
    setup_workspace(
        dir.path(),
        "packages:\n  - 'libs/*'\n  - 'apps/*'\n  - 'actions/*'\n  - 'configs/*'",
        &[
            ("libs/logger", "@scope/logger"),
            ("libs/env-config", "@scope/env-config"),
            ("libs/constants", "@scope/constants"),
            ("apps/automerge", "@scope/automerge"),
            ("apps/code-review-bot", "@scope/code-review-bot"),
            (
                "actions/pnpm-workspace-matrix",
                "@scope/pnpm-workspace-matrix",
            ),
            ("configs/eslint", "@scope/eslint-config"),
        ],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path(), &OsFs).unwrap();
    assert_eq!(topology.len(), 7);
    assert!(topology.find_by_name("@scope/logger").is_some());
    assert!(topology.find_by_name("@scope/automerge").is_some());
    assert!(topology.find_by_name("@scope/eslint-config").is_some());
}
