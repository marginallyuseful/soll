use filescope_core::vfs::MemoryFs;
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use std::path::Path;

/// Helper to create a minimal pnpm workspace.
fn setup_workspace(
    fs: &mut MemoryFs,
    yaml: &str,
    packages: &[(&str, &str)], // (relative_path, package_name)
) {
    fs.add_file("project/pnpm-workspace.yaml", yaml);
    for (rel_path, pkg_name) in packages {
        fs.add_file(
            &format!("project/{}/package.json", rel_path),
            &format!(r#"{{ "name": "{}", "main": "src/index.ts" }}"#, pkg_name),
        );
    }
}

#[test]
fn pnpm_discovery_single_package() {
    let mut fs = MemoryFs::new();
    setup_workspace(
        &mut fs,
        "packages:\n  - 'libs/*'",
        &[("libs/logger", "@scope/logger")],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    let pkg = topology.find_by_name("@scope/logger").unwrap();
    assert_eq!(pkg.name, "@scope/logger");
    assert_eq!(pkg.main_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn pnpm_discovery_multiple_patterns() {
    let mut fs = MemoryFs::new();
    setup_workspace(
        &mut fs,
        "packages:\n  - 'libs/*'\n  - 'apps/*'",
        &[("libs/logger", "@scope/logger"), ("apps/web", "@scope/web")],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/logger").is_some());
    assert!(topology.find_by_name("@scope/web").is_some());
}

#[test]
fn pnpm_discovery_nested_patterns() {
    let mut fs = MemoryFs::new();
    setup_workspace(
        &mut fs,
        "packages:\n  - 'packages/**'",
        &[
            ("packages/core", "@scope/core"),
            ("packages/ui/button", "@scope/button"),
        ],
    );
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 2);
    assert!(topology.find_by_name("@scope/core").is_some());
    assert!(topology.find_by_name("@scope/button").is_some());
}

#[test]
fn pnpm_discovery_no_yaml_file() {
    let mut fs = MemoryFs::new();
    fs.add_dir("project");
    let discovery = PnpmWorkspaceDiscovery::new();
    let result = discovery.discover(Path::new("project"), &fs);
    assert!(result.is_err());
}

#[test]
fn pnpm_discovery_empty_packages() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages: []");
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert!(topology.is_empty());
}

#[test]
fn pnpm_discovery_skips_dirs_without_package_json() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    // Create one dir with package.json and one without.
    fs.add_file(
        "project/libs/logger/package.json",
        r#"{ "name": "@scope/logger" }"#,
    );
    fs.add_dir("project/libs/orphan");

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 1);
    assert!(topology.find_by_name("@scope/logger").is_some());
}

#[test]
fn pnpm_discovery_workspace_root_path() {
    let mut fs = MemoryFs::new();
    setup_workspace(&mut fs, "packages:\n  - 'libs/*'", &[("libs/a", "a")]);
    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.root(), Path::new("project"));
}

#[test]
fn pnpm_discovery_package_without_name() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    // Package.json without a name field.
    fs.add_file(
        "project/libs/unnamed/package.json",
        r#"{ "main": "src/index.ts" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    // Packages without names are skipped since they can't be looked up.
    assert!(topology.is_empty());
}

#[test]
fn pnpm_discovery_target_repo_structure() {
    // Simulates the target repo structure from the brief.
    let mut fs = MemoryFs::new();
    setup_workspace(
        &mut fs,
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
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    assert_eq!(topology.len(), 7);
    assert!(topology.find_by_name("@scope/logger").is_some());
    assert!(topology.find_by_name("@scope/automerge").is_some());
    assert!(topology.find_by_name("@scope/eslint-config").is_some());
}
