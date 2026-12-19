use soll_core::vfs::MemoryFs;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::WorkspaceDiscovery;
use soll_resolver::pnpm_discovery::PnpmWorkspaceDiscovery;
use soll_resolver::types::PackageJson;
use soll_resolver::typescript::resolve_workspace_package;
use std::path::{Path, PathBuf};

// -- SER-001: PackageJson types field parsing --

#[test]
fn source_entry_types_field_parsed() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "types": "src/index.ts" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_typings_field_parsed_as_types() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "typings": "src/index.ts" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_types_preferred_over_typings() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "types": "src/index.ts", "typings": "lib/index.d.ts" }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.types.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_no_types_field() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "name": "foo" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.types, None);
}

// -- SER-001: source_entry_point() method --

#[test]
fn source_entry_point_returns_types_when_present() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "types": "src/index.ts", "main": "dist/index.cjs" }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.source_entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn source_entry_point_returns_none_when_no_types() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "main": "dist/index.cjs" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.source_entry_point(), None);
}

// -- SER-002: exports types condition --

#[test]
fn source_entry_point_from_exports_types_condition() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.source_entry_point(), Some("./src/index.ts".to_string()));
}

#[test]
fn source_entry_point_types_field_preferred_over_exports_types() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "types": "src/index.ts", "exports": { ".": { "types": "./types/index.d.ts", "import": "./dist/index.mjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    // Top-level types field takes priority over exports types condition
    assert_eq!(pkg.source_entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn source_entry_point_none_when_no_types_anywhere() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "import": "./dist/index.mjs", "default": "./dist/index.js" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.source_entry_point(), None);
}

// -- SER-002: existing entry_point() and resolve_export() unchanged --

#[test]
fn source_entry_entry_point_still_prefers_main() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "main": "dist/index.cjs", "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    // entry_point() still returns main, not types
    assert_eq!(pkg.entry_point(), Some("dist/index.cjs".to_string()));
}

#[test]
fn source_entry_resolve_export_uses_types_condition() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs", "require": "./dist/index.cjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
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
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file(
        "project/libs/server/package.json",
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs", "types": "src/index.ts" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
    assert_eq!(pkg.main_entry.as_deref(), Some("dist/index.cjs"));
}

#[test]
fn source_entry_discovery_from_exports_types_condition() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file(
        "project/libs/server/package.json",
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs", "exports": { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } } }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("./src/index.ts"));
}

#[test]
fn source_entry_discovery_probes_src_index_ts() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/server/src/index.ts", "export {}");
    fs.add_file(
        "project/libs/server/package.json",
        r#"{ "name": "@trpc/server", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_discovery_probes_src_index_tsx() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/button/src/index.tsx", "export {}");
    fs.add_file(
        "project/libs/button/package.json",
        r#"{ "name": "@ui/button", "main": "dist/index.js" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@ui/button").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.tsx"));
}

#[test]
fn source_entry_discovery_no_source_entry_when_nothing_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file(
        "project/libs/config/package.json",
        r#"{ "name": "@scope/config", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@scope/config").unwrap();
    assert_eq!(pkg.source_entry, None);
}

// -- SER-005: resolve_workspace_package prefers source_entry --

#[test]
fn source_entry_resolve_prefers_source_over_main() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/server/src/index.ts", "export {}");
    fs.add_file(
        "project/packages/server/dist/index.cjs",
        "module.exports = {}",
    );

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: Some("src/index.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg_dir.join("src/index.ts")));
}

#[test]
fn source_entry_resolve_falls_back_to_main() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/packages/server/dist/index.cjs",
        "module.exports = {}",
    );

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.cjs".to_string()),
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg_dir.join("dist/index.cjs")));
}

#[test]
fn source_entry_resolve_without_entry_file_resolves_to_no_file() {
    let fs = MemoryFs::new();

    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: PathBuf::from("project/packages/server"),
        main_entry: None,
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, None);
}

#[test]
fn source_entry_resolve_probes_the_source_when_types_and_main_are_not_built() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/server/src/index.ts", "export {}");
    fs.add_file(
        "project/libs/server/package.json",
        r#"{ "name": "@trpc/server", "main": "dist/index.js", "types": "dist/index.d.ts" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("dist/index.d.ts"));

    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg.path.join("src/index.ts")));
}

#[test]
fn source_entry_resolve_probes_the_source_when_the_exports_targets_are_not_built() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/server/src/index.tsx", "export {}");
    fs.add_file(
        "project/libs/server/package.json",
        r#"{ "name": "@trpc/server", "exports": { ".": { "types": "./dist/index.d.ts", "import": "./dist/index.mjs" } } }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@trpc/server").unwrap();

    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg.path.join("src/index.tsx")));
}

#[test]
fn source_entry_resolve_probes_the_source_next_to_a_main_entry_that_is_not_built() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/server/lib/main.ts", "export {}");

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("./lib/main.js".to_string()),
        source_entry: Some("./lib/main.d.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg_dir.join("lib/main.ts")));
}

#[test]
fn source_entry_resolve_prefers_a_built_entry_over_the_source_probe() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/packages/server/src/index.ts", "export {}");
    fs.add_file("project/packages/server/dist/index.d.ts", "export {}");

    let pkg_dir = PathBuf::from("project/packages/server");
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: Some("dist/index.js".to_string()),
        source_entry: Some("dist/index.d.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(PathBuf::from("project"), packages);
    let result = resolve_workspace_package("@trpc/server", &topology, &fs);
    assert_eq!(result, Some(pkg_dir.join("dist/index.d.ts")));
}

// -- DAR-002: Nested conditional exports in resolve_types_condition --

#[test]
fn source_entry_point_nested_import_types_condition() {
    // Exports like { ".": { "import": { "types": "./src/index.d.mts", "default": "./dist/index.mjs" } } }
    // should resolve source_entry_point() to the nested types value.
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "import": { "types": "./src/index.d.mts", "default": "./dist/index.mjs" } } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.source_entry_point(),
        Some("./src/index.d.mts".to_string())
    );
}

#[test]
fn source_entry_point_nested_require_types_condition() {
    // Exports like { ".": { "require": { "types": "./src/index.d.cts", "default": "./dist/index.cjs" } } }
    // should resolve source_entry_point() to the nested types value.
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "require": { "types": "./src/index.d.cts", "default": "./dist/index.cjs" } } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.source_entry_point(),
        Some("./src/index.d.cts".to_string())
    );
}

#[test]
fn source_entry_point_top_level_types_preferred_over_nested() {
    // When both top-level "types" and nested "import" → "types" exist,
    // the direct "types" condition should win.
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "types": "./src/index.d.ts", "import": { "types": "./src/index.d.mts", "default": "./dist/index.mjs" } } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    // Direct "types" at the condition level takes priority
    assert_eq!(
        pkg.source_entry_point(),
        Some("./src/index.d.ts".to_string())
    );
}

#[test]
fn source_entry_point_nested_default_types_condition() {
    // Exports like { ".": { "default": { "types": "./src/index.d.ts", "default": "./dist/index.js" } } }
    // should also find the nested types.
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "default": { "types": "./src/index.d.ts", "default": "./dist/index.js" } } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.source_entry_point(),
        Some("./src/index.d.ts".to_string())
    );
}

// -- DAR-004: Broader source probing candidates --

#[test]
fn source_entry_discovery_probes_lib_index_ts() {
    // Packages with lib/index.ts but no src/index.ts should get source_entry.
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/utils/lib/index.ts", "export {}");
    fs.add_file(
        "project/libs/utils/package.json",
        r#"{ "name": "@scope/utils", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@scope/utils").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("lib/index.ts"));
}

#[test]
fn source_entry_discovery_probes_root_index_ts() {
    // Packages with index.ts at root (but no src/ or lib/) should get source_entry.
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/config/index.ts", "export {}");
    fs.add_file(
        "project/libs/config/package.json",
        r#"{ "name": "@scope/config", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@scope/config").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("index.ts"));
}

#[test]
fn source_entry_discovery_src_preferred_over_lib() {
    // When both src/index.ts and lib/index.ts exist, src/ should win.
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/core/src/index.ts", "export {}");
    fs.add_file("project/libs/core/lib/index.ts", "export {}");
    fs.add_file(
        "project/libs/core/package.json",
        r#"{ "name": "@scope/core", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@scope/core").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("src/index.ts"));
}

#[test]
fn source_entry_discovery_lib_preferred_over_root() {
    // When both lib/index.ts and root index.ts exist, lib/ should win.
    let mut fs = MemoryFs::new();
    fs.add_file("project/pnpm-workspace.yaml", "packages:\n  - 'libs/*'");
    fs.add_file("project/libs/helpers/lib/index.ts", "export {}");
    fs.add_file("project/libs/helpers/index.ts", "export {}");
    fs.add_file(
        "project/libs/helpers/package.json",
        r#"{ "name": "@scope/helpers", "main": "dist/index.cjs" }"#,
    );

    let discovery = PnpmWorkspaceDiscovery::new();
    let topology = discovery.discover(Path::new("project"), &fs).unwrap();
    let pkg = topology.find_by_name("@scope/helpers").unwrap();
    assert_eq!(pkg.source_entry.as_deref(), Some("lib/index.ts"));
}
