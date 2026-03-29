use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::WorkspaceDiscovery;
use filescope_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use filescope_resolver::types::PackageJson;
use filescope_resolver::typescript::resolve_workspace_package;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

// -- SER-001: PackageJson types field parsing --

#[test]
fn source_entry_types_field_parsed() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(&pkg_path, r#"{ "types": "src/index.ts" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_typings_field_parsed_as_types() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(&pkg_path, r#"{ "typings": "src/index.ts" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_types_preferred_over_typings() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "types": "src/index.ts", "typings": "lib/index.d.ts" }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_no_types_field() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(&pkg_path, r#"{ "name": "foo" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.types, None);
}

// -- SER-001: source_entry_point() method --

#[test]
fn source_entry_point_returns_types_when_present() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "types": "src/index.ts", "main": "dist/index.cjs" }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.source_entry_point(), Some("src/index.ts"));
}

#[test]
fn source_entry_point_returns_none_when_no_types() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(&pkg_path, r#"{ "main": "dist/index.cjs" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.source_entry_point(), None);
}

// -- SER-002: exports types condition --

#[test]
fn source_entry_point_from_exports_types_condition() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.source_entry_point(), Some("./src/index.ts"));
}

#[test]
fn source_entry_point_types_field_preferred_over_exports_types() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "types": "src/index.ts", "exports": { ".": { "types": "./types/index.d.ts", "import": "./dist/index.mjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    // Top-level types field takes priority over exports types condition
    assert_eq!(pkg.source_entry_point(), Some("src/index.ts"));
}

#[test]
fn source_entry_point_none_when_no_types_anywhere() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "import": "./dist/index.mjs", "default": "./dist/index.js" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    assert_eq!(pkg.source_entry_point(), None);
}

// -- SER-002: existing entry_point() and resolve_export() unchanged --

#[test]
fn source_entry_entry_point_still_prefers_main() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "main": "dist/index.cjs", "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    // entry_point() still returns main, not types
    assert_eq!(pkg.entry_point(), Some("dist/index.cjs"));
}

#[test]
fn source_entry_resolve_export_uses_types_condition() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs", "require": "./dist/index.cjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path).unwrap();
    // resolve_export now returns the types condition first
    assert_eq!(pkg.resolve_export("."), Some("./src/index.ts".to_string()));
}

// -- SER-003: WorkspacePackage source_entry field --

#[test]
fn source_entry_workspace_package_has_source_entry_field() {
    let pkg = WorkspacePackage {
        name: "test".to_string(),
        path: PathBuf::from("/pkg"),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    };
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_workspace_package_source_entry_none() {
    let pkg = WorkspacePackage {
        name: "test".to_string(),
        path: PathBuf::from("/pkg"),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: None,
    };
    assert_eq!(pkg.source_entry, None);
}

// -- SER-004: pnpm discovery populates source_entry --

#[test]
fn source_entry_discovery_from_types_field() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/server");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs", "types": "src/index.ts" }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path()).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
    assert_eq!(pkg.main_entry.as_deref(), Some("dist/index.cjs"));
}

#[test]
fn source_entry_discovery_from_exports_types_condition() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/server");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs", "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path()).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("./src/index.ts"));
}

#[test]
fn source_entry_discovery_probes_src_index_ts() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/server");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(pkg_dir.join("src/index.ts"), "export {}").unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs" }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path()).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_discovery_probes_src_index_tsx() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/button");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(pkg_dir.join("src/index.tsx"), "export {}").unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@ui/button", "main": "dist/index.js" }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path()).unwrap();
    let pkg = topology.find_by_name("@ui/button").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.tsx"));
}

#[test]
fn source_entry_discovery_no_source_entry_when_nothing_found() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("pnpm-workspace.yaml"),
        "packages:\n  - 'libs/*'",
    )
    .unwrap();
    let pkg_dir = dir.path().join("libs/config");
    fs::create_dir_all(&pkg_dir).unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@scope/config", "main": "dist/index.cjs" }"#,
    )
    .unwrap();

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(dir.path()).unwrap();
    let pkg = topology.find_by_name("@scope/config").unwrap();
    assert_eq!(pkg.source_entry, None);
}

// -- SER-005: resolve_workspace_package prefers source_entry --

#[test]
fn source_entry_resolve_prefers_source_over_main() {
    let root = PathBuf::from("/workspace");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: PathBuf::from("/workspace/packages/server"),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology);
    assert_eq!(
        result,
        Some(PathBuf::from("/workspace/packages/server/src/index.ts"))
    );
}

#[test]
fn source_entry_resolve_falls_back_to_main() {
    let root = PathBuf::from("/workspace");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: PathBuf::from("/workspace/packages/server"),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology);
    assert_eq!(
        result,
        Some(PathBuf::from("/workspace/packages/server/dist/index.cjs"))
    );
}

#[test]
fn source_entry_resolve_falls_back_to_package_dir() {
    let root = PathBuf::from("/workspace");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: PathBuf::from("/workspace/packages/server"),
        main_entry: None,
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let result = resolve_workspace_package("@trpc/server", &topology);
    assert_eq!(result, Some(PathBuf::from("/workspace/packages/server")));
}
