/// Tests for relative import resolution improvements (plan 10).
///
/// Covers:
/// - REL-001: Exact-extension fast path in `probe_extensions`
/// - REL-002: Workspace package subpath resolution
/// - REL-003: Path normalization consistency (resolver-side)
///
/// Graph-level integration tests for REL-003 live in
/// `crates/graph/tests/relative_import_graph_tests.rs`.
use soll_core::vfs::MemoryFs;
use soll_core::workspace::{WorkspacePackage, WorkspaceTopology};
use soll_core::{ErrorCode, Interner};
use soll_resolver::extension_probing::probe_extensions;
use soll_resolver::types::{Resolve, ResolvedModule};
use soll_resolver::typescript::TypeScriptResolver;
use std::path::PathBuf;

// ============================================================
// REL-001: Exact-extension fast path in probe_extensions
// ============================================================

#[test]
fn probe_extensions_exact_ts_extension_exists() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export const x = 1;");

    // When the base path already has a .ts extension and the file exists,
    // probe_extensions should return it directly without appending more extensions.
    let result = probe_extensions(&PathBuf::from("project/utils.ts"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/utils.ts")));
}

#[test]
fn probe_extensions_exact_tsx_extension_exists() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/Component.tsx", "export default function C() {}");

    let result = probe_extensions(&PathBuf::from("project/Component.tsx"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/Component.tsx")));
}

#[test]
fn probe_extensions_exact_dts_extension_exists() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/types.d.ts", "export type Foo = string;");

    let result = probe_extensions(&PathBuf::from("project/types.d.ts"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/types.d.ts")));
}

#[test]
fn probe_extensions_exact_mts_extension_exists() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.mts", "export const x = 1;");

    let result = probe_extensions(&PathBuf::from("project/utils.mts"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/utils.mts")));
}

#[test]
fn probe_extensions_exact_cts_extension_exists() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.cts", "export const x = 1;");

    let result = probe_extensions(&PathBuf::from("project/utils.cts"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/utils.cts")));
}

#[test]
fn probe_extensions_exact_ts_extension_not_found() {
    let fs = MemoryFs::new();

    // File doesn't exist — should return None, not try nonexistent.ts.ts
    let result = probe_extensions(&PathBuf::from("project/nonexistent.ts"), &fs);
    assert_eq!(result, None);
}

#[test]
fn probe_extensions_extensionless_still_works() {
    // Existing behavior must be preserved: extensionless probing still appends .ts etc.
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "");

    let result = probe_extensions(&PathBuf::from("project/utils"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/utils.ts")));
}

#[test]
fn probe_extensions_js_remap_still_works() {
    // Existing behavior: .js → .ts remapping still works.
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "");

    let result = probe_extensions(&PathBuf::from("project/utils.js"), &fs);
    assert_eq!(result, Some(PathBuf::from("project/utils.ts")));
}

// ============================================================
// REL-002: Workspace package subpath resolution
// ============================================================

fn make_subpath_workspace(fs: &mut MemoryFs) -> WorkspaceTopology {
    // Create @scope/server package with subpath files.
    fs.add_file(
        "project/packages/server/package.json",
        r#"{
            "name": "@scope/server",
            "main": "src/index.ts",
            "exports": {
                ".": "./src/index.ts",
                "./adapters/fetch": "./src/adapters/fetch.ts"
            }
        }"#,
    );
    fs.add_file(
        "project/packages/server/src/index.ts",
        "export const server = {};",
    );
    fs.add_file(
        "project/packages/server/src/adapters/fetch.ts",
        "export const fetchAdapter = {};",
    );

    // Create @scope/client package (simple, no subpath exports).
    fs.add_file(
        "project/packages/client/package.json",
        r#"{ "name": "@scope/client", "main": "src/index.ts" }"#,
    );
    fs.add_file(
        "project/packages/client/src/index.ts",
        "export const client = {};",
    );
    fs.add_file(
        "project/packages/client/src/utils/helper.ts",
        "export const help = {};",
    );

    // Create app that imports from these packages.
    fs.add_file("project/apps/web/src/main.ts", "");

    WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![
            WorkspacePackage {
                name: "@scope/server".to_string(),
                path: PathBuf::from("project/packages/server"),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
            WorkspacePackage {
                name: "@scope/client".to_string(),
                path: PathBuf::from("project/packages/client"),
                main_entry: Some("src/index.ts".to_string()),
                source_entry: Some("src/index.ts".to_string()),
            },
        ],
    )
}

#[test]
fn workspace_subpath_via_exports_map() {
    let mut fs = MemoryFs::new();
    let topology = make_subpath_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/server/adapters/fetch", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("project/packages/server/src/adapters/fetch.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn workspace_subpath_via_filesystem_probe() {
    let mut fs = MemoryFs::new();
    let topology = make_subpath_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // @scope/client/src/utils/helper — no matching exports entry, but file exists.
    let from = PathBuf::from("project/apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/client/src/utils/helper", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("project/packages/client/src/utils/helper.ts")
            );
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn workspace_subpath_not_found_is_unresolved_not_external() {
    let mut fs = MemoryFs::new();
    let topology = make_subpath_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // @scope/server/nonexistent — subpath doesn't exist in exports or filesystem.
    let from = PathBuf::from("project/apps/web/src/main.ts");
    let diagnostic = resolver
        .resolve("@scope/server/nonexistent", &from, &mut interner, &fs)
        .expect_err("a missing workspace subpath is not an external package");

    assert_eq!(diagnostic.code, ErrorCode::UnresolvedImport);
    assert!(
        diagnostic.message.contains("'@scope/server/nonexistent'"),
        "{}",
        diagnostic.message
    );
    assert!(
        diagnostic.message.contains("'@scope/server'"),
        "{}",
        diagnostic.message
    );
}

#[test]
fn workspace_exact_name_still_works() {
    let mut fs = MemoryFs::new();
    let topology = make_subpath_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // Exact workspace package name should still resolve to the package entry point.
    let from = PathBuf::from("project/apps/web/src/main.ts");
    let result = resolver
        .resolve("@scope/server", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/packages/server/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn non_workspace_scoped_package_still_external() {
    let mut fs = MemoryFs::new();
    let topology = make_subpath_workspace(&mut fs);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // @other/pkg is not a workspace package — should remain External.
    let from = PathBuf::from("project/apps/web/src/main.ts");
    let result = resolver
        .resolve("@other/pkg/sub", &from, &mut interner, &fs)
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
    let mut fs = MemoryFs::new();

    // Create unscoped "utils" package with a subpath file.
    fs.add_file(
        "project/packages/utils/package.json",
        r#"{ "name": "utils", "main": "src/index.ts" }"#,
    );
    fs.add_file("project/packages/utils/src/index.ts", "");
    fs.add_file("project/packages/utils/src/helpers/format.ts", "");

    fs.add_file("project/apps/web/src/main.ts", "");

    let topology = WorkspaceTopology::new(
        PathBuf::from("project"),
        vec![WorkspacePackage {
            name: "utils".to_string(),
            path: PathBuf::from("project/packages/utils"),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: Some("src/index.ts".to_string()),
        }],
    );
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/apps/web/src/main.ts");
    let result = resolver
        .resolve("utils/src/helpers/format", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("project/packages/utils/src/helpers/format.ts")
            );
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
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");
    fs.add_file("project/src/consumer.ts", "");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/src/consumer.ts");
    let result = resolver.resolve(".", &from, &mut interner, &fs).unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn bare_dot_resolves_to_index_tsx_in_same_directory() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.tsx", "export default function C() {}");
    fs.add_file("project/src/consumer.tsx", "");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    let from = PathBuf::from("project/src/consumer.tsx");
    let result = resolver.resolve(".", &from, &mut interner, &fs).unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/src/index.tsx"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

// ============================================================
// REL-003: Path normalization consistency (resolver-side)
// ============================================================

#[test]
fn relative_import_with_parent_dir_components() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/a/foo.ts", "");
    fs.add_file("project/src/b/bar.ts", "");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // From src/a/foo.ts, import ../b/bar should resolve to src/b/bar.ts
    let from = PathBuf::from("project/src/a/foo.ts");
    let result = resolver
        .resolve("../b/bar", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            // The resolved path must be normalized (no .. components).
            assert_eq!(path, PathBuf::from("project/src/b/bar.ts"));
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
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/utils.ts", "");
    fs.add_file("project/src/main.ts", "");

    let topology = WorkspaceTopology::new(PathBuf::from("project"), vec![]);
    let resolver = TypeScriptResolver::new(topology, PathBuf::from("project"));
    let mut interner = Interner::new();

    // From src/main.ts, import ./utils should resolve cleanly.
    let from = PathBuf::from("project/src/main.ts");
    let result = resolver
        .resolve("./utils", &from, &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, PathBuf::from("project/src/utils.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}
