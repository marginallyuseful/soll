/// Tests for relative import resolution improvements (plan 10).
///
/// Covers:
/// - REL-001: Exact-extension fast path in `probe_extensions`
/// - REL-002: Workspace package subpath resolution
/// - REL-003: Path normalization consistency (resolver-side)
///
/// Graph-level integration tests for REL-003 live in
/// `crates/graph/tests/relative_import_graph_tests.rs`.
use filescope_core::vfs::OsFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::Interner;
use filescope_resolver::extension_probing::probe_extensions;
use filescope_resolver::types::{Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;
use std::fs;
use std::path::Path;
use tempfile::tempdir;

// ============================================================
// REL-001: Exact-extension fast path in probe_extensions
// ============================================================

#[test]
fn probe_extensions_exact_ts_extension_exists() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("utils.ts");
    fs::write(&target, "export const x = 1;").unwrap();

    // When the base path already has a .ts extension and the file exists,
    // probe_extensions should return it directly without appending more extensions.
    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, Some(target));
}

#[test]
fn probe_extensions_exact_tsx_extension_exists() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("Component.tsx");
    fs::write(&target, "export default function C() {}").unwrap();

    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, Some(target));
}

#[test]
fn probe_extensions_exact_dts_extension_exists() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("types.d.ts");
    fs::write(&target, "export type Foo = string;").unwrap();

    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, Some(target));
}

#[test]
fn probe_extensions_exact_mts_extension_exists() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("utils.mts");
    fs::write(&target, "export const x = 1;").unwrap();

    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, Some(target));
}

#[test]
fn probe_extensions_exact_cts_extension_exists() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("utils.cts");
    fs::write(&target, "export const x = 1;").unwrap();

    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, Some(target));
}

#[test]
fn probe_extensions_exact_ts_extension_not_found() {
    let dir = tempdir().unwrap();
    let target = dir.path().join("nonexistent.ts");

    // File doesn't exist — should return None, not try nonexistent.ts.ts
    let result = probe_extensions(&target, &OsFs);
    assert_eq!(result, None);
}

#[test]
fn probe_extensions_extensionless_still_works() {
    // Existing behavior must be preserved: extensionless probing still appends .ts etc.
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("utils.ts"), "").unwrap();

    let result = probe_extensions(&dir.path().join("utils"), &OsFs);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

#[test]
fn probe_extensions_js_remap_still_works() {
    // Existing behavior: .js → .ts remapping still works.
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("utils.ts"), "").unwrap();

    let result = probe_extensions(&dir.path().join("utils.js"), &OsFs);
    assert_eq!(result, Some(dir.path().join("utils.ts")));
}

// ============================================================
// REL-002: Workspace package subpath resolution
// ============================================================

fn make_subpath_workspace(root: &Path) -> WorkspaceTopology {
    // Create @scope/server package with subpath files.
    let server_dir = root.join("packages/server");
    fs::create_dir_all(server_dir.join("src/adapters")).unwrap();
    fs::write(
        server_dir.join("package.json"),
        r#"{
            "name": "@scope/server",
            "main": "src/index.ts",
            "exports": {
                ".": "./src/index.ts",
                "./adapters/fetch": "./src/adapters/fetch.ts"
            }
        }"#,
    )
    .unwrap();
    fs::write(server_dir.join("src/index.ts"), "export const server = {};").unwrap();
    fs::write(
        server_dir.join("src/adapters/fetch.ts"),
        "export const fetchAdapter = {};",
    )
    .unwrap();

    // Create @scope/client package (simple, no subpath exports).
    let client_dir = root.join("packages/client");
    fs::create_dir_all(client_dir.join("src/utils")).unwrap();
    fs::write(
        client_dir.join("package.json"),
        r#"{ "name": "@scope/client", "main": "src/index.ts" }"#,
    )
    .unwrap();
    fs::write(client_dir.join("src/index.ts"), "export const client = {};").unwrap();
    fs::write(
        client_dir.join("src/utils/helper.ts"),
        "export const help = {};",
    )
    .unwrap();

    // Create app that imports from these packages.
    let app_dir = root.join("apps/web/src");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("main.ts"), "").unwrap();

    WorkspaceTopology::new(
        root.to_path_buf(),
        vec![
            WorkspacePackage {
                name: "@scope/server".to_string(),
                path: server_dir,
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
            WorkspacePackage {
                name: "@scope/client".to_string(),
                path: client_dir,
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
        ],
    )
}

#[test]
fn workspace_subpath_via_exports_map() {
    let dir = tempdir().unwrap();
    let topology = make_subpath_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/server/adapters/fetch", &from, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                dir.path().join("packages/server/src/adapters/fetch.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn workspace_subpath_via_filesystem_probe() {
    let dir = tempdir().unwrap();
    let topology = make_subpath_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // @scope/client/src/utils/helper — no matching exports entry, but file exists.
    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve(
            "@scope/client/src/utils/helper",
            &from,
            &mut interner,
            &OsFs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("packages/client/src/utils/helper.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn workspace_subpath_not_found_falls_back_to_external() {
    let dir = tempdir().unwrap();
    let topology = make_subpath_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // @scope/server/nonexistent — subpath doesn't exist in exports or filesystem.
    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/server/nonexistent", &from, &mut interner, &OsFs)
        .unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "@scope/server/nonexistent".to_string()
        }
    );
}

#[test]
fn workspace_exact_name_still_works() {
    let dir = tempdir().unwrap();
    let topology = make_subpath_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // Exact workspace package name should still resolve to the package entry point.
    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/server", &from, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("packages/server/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn non_workspace_scoped_package_still_external() {
    let dir = tempdir().unwrap();
    let topology = make_subpath_workspace(dir.path());
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // @other/pkg is not a workspace package — should remain External.
    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve("@other/pkg/sub", &from, &mut interner, &OsFs)
        .unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "@other/pkg/sub".to_string()
        }
    );
}

#[test]
fn workspace_subpath_unscoped_package() {
    let dir = tempdir().unwrap();

    // Create unscoped "utils" package with a subpath file.
    let utils_dir = dir.path().join("packages/utils");
    fs::create_dir_all(utils_dir.join("src/helpers")).unwrap();
    fs::write(
        utils_dir.join("package.json"),
        r#"{ "name": "utils", "main": "src/index.ts" }"#,
    )
    .unwrap();
    fs::write(utils_dir.join("src/index.ts"), "").unwrap();
    fs::write(utils_dir.join("src/helpers/format.ts"), "").unwrap();

    let app_dir = dir.path().join("apps/web/src");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(app_dir.join("main.ts"), "").unwrap();

    let topology = WorkspaceTopology::new(
        dir.path().to_path_buf(),
        vec![WorkspacePackage {
            name: "utils".to_string(),
            path: utils_dir.clone(),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: Some("src/index.ts".to_string()),
        }],
    );
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from = dir.path().join("apps/web/src/main.ts");
    let result = resolver
        .resolve("utils/src/helpers/format", &from, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, utils_dir.join("src/helpers/format.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// ============================================================
// REL-004: Bare `.` directory specifier
// ============================================================

#[test]
fn bare_dot_resolves_to_index_in_same_directory() {
    // Covers `import * as Foo from '.'` — a bare current-directory specifier
    // that TypeScript resolves the same as `'./index'`.
    let dir = tempdir().unwrap();
    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/index.ts"), "export const x = 1;").unwrap();
    fs::write(dir.path().join("src/consumer.ts"), "").unwrap();

    let from = dir.path().join("src/consumer.ts");
    let result = resolver.resolve(".", &from, &mut interner, &OsFs).unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn bare_dot_resolves_to_index_tsx_in_same_directory() {
    let dir = tempdir().unwrap();
    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("src/index.tsx"),
        "export default function C() {}",
    )
    .unwrap();
    fs::write(dir.path().join("src/consumer.tsx"), "").unwrap();

    let from = dir.path().join("src/consumer.tsx");
    let result = resolver.resolve(".", &from, &mut interner, &OsFs).unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("src/index.tsx"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// ============================================================
// REL-003: Path normalization consistency (resolver-side)
// ============================================================

#[test]
fn relative_import_with_parent_dir_components() {
    let dir = tempdir().unwrap();
    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    // Create files: src/a/foo.ts and src/b/bar.ts
    fs::create_dir_all(dir.path().join("src/a")).unwrap();
    fs::create_dir_all(dir.path().join("src/b")).unwrap();
    fs::write(dir.path().join("src/a/foo.ts"), "").unwrap();
    fs::write(dir.path().join("src/b/bar.ts"), "").unwrap();

    // From src/a/foo.ts, import ../b/bar should resolve to src/b/bar.ts
    let from = dir.path().join("src/a/foo.ts");
    let result = resolver
        .resolve("../b/bar", &from, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            // The resolved path must be normalized (no .. components).
            assert_eq!(path, dir.path().join("src/b/bar.ts"));
            assert!(
                !path.to_string_lossy().contains(".."),
                "resolved path should not contain '..' components"
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn relative_import_with_dot_components() {
    let dir = tempdir().unwrap();
    let topology = WorkspaceTopology::new(dir.path().to_path_buf(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/utils.ts"), "").unwrap();
    fs::write(dir.path().join("src/main.ts"), "").unwrap();

    // From src/main.ts, import ./utils should resolve cleanly.
    let from = dir.path().join("src/main.ts");
    let result = resolver
        .resolve("./utils", &from, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, dir.path().join("src/utils.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}
