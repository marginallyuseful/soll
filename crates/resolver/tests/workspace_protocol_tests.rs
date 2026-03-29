use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_resolver::typescript::{resolve_workspace_package, resolve_workspace_specifier};
use std::path::PathBuf;

fn make_topology() -> WorkspaceTopology {
    let root = PathBuf::from("/workspace");
    let packages = vec![
        WorkspacePackage {
            name: "@scope/logger".to_string(),
            path: PathBuf::from("/workspace/libs/logger"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/env-config".to_string(),
            path: PathBuf::from("/workspace/libs/env-config"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: None,
        },
        WorkspacePackage {
            name: "@scope/no-main".to_string(),
            path: PathBuf::from("/workspace/libs/no-main"),
            main_entry: None,
            source_entry: None,
        },
    ];
    WorkspaceTopology::new(root, packages)
}

// -- resolve_workspace_specifier --

#[test]
fn workspace_protocol_resolve_specifier_found() {
    let topology = make_topology();
    let result = resolve_workspace_specifier("@scope/logger", &topology);
    assert_eq!(result, Some(PathBuf::from("/workspace/libs/logger")));
}

#[test]
fn workspace_protocol_resolve_specifier_not_found() {
    let topology = make_topology();
    let result = resolve_workspace_specifier("@scope/nonexistent", &topology);
    assert_eq!(result, None);
}

// -- resolve_workspace_package --

#[test]
fn workspace_protocol_resolve_package_with_main() {
    let topology = make_topology();
    let result = resolve_workspace_package("@scope/logger", &topology);
    assert_eq!(
        result,
        Some(PathBuf::from("/workspace/libs/logger/src/index.ts"))
    );
}

#[test]
fn workspace_protocol_resolve_package_env_config() {
    let topology = make_topology();
    let result = resolve_workspace_package("@scope/env-config", &topology);
    assert_eq!(
        result,
        Some(PathBuf::from("/workspace/libs/env-config/src/index.ts"))
    );
}

#[test]
fn workspace_protocol_resolve_package_no_main() {
    let topology = make_topology();
    let result = resolve_workspace_package("@scope/no-main", &topology);
    // Without a main entry, returns the package directory itself.
    assert_eq!(result, Some(PathBuf::from("/workspace/libs/no-main")));
}

#[test]
fn workspace_protocol_resolve_package_not_found() {
    let topology = make_topology();
    let result = resolve_workspace_package("@scope/nonexistent", &topology);
    assert_eq!(result, None);
}

#[test]
fn workspace_protocol_resolve_package_external() {
    let topology = make_topology();
    // Third-party packages are not in the topology.
    let result = resolve_workspace_package("zod", &topology);
    assert_eq!(result, None);
}
