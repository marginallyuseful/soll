/// Tests for resolver crate VFS integration.
///
/// Covers:
/// - VFS-003: probe_extensions accepts &dyn Vfs
/// - VFS-004: PackageJson::from_path accepts &dyn Vfs
/// - VFS-005: workspace discovery and TypeScriptResolver accept &dyn Vfs
///
/// These tests use MemoryFs exclusively — no tempdir, no real filesystem.
use filescope_core::vfs::MemoryFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::Interner;
use filescope_resolver::extension_probing::probe_extensions;
use filescope_resolver::types::{PackageJson, Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;
use filescope_resolver::workspace_util::probe_source_entry;
use std::path::Path;

// ============================================================
// VFS-003: probe_extensions with MemoryFs
// ============================================================

#[test]
fn vfs_probe_extensions_ts() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "");

    let result = probe_extensions(Path::new("src/utils"), &fs);
    assert_eq!(result, Some("src/utils.ts".into()));
}

#[test]
fn vfs_probe_extensions_tsx() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/Component.tsx", "");

    let result = probe_extensions(Path::new("src/Component"), &fs);
    assert_eq!(result, Some("src/Component.tsx".into()));
}

#[test]
fn vfs_probe_extensions_index_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils/index.ts", "");

    let result = probe_extensions(Path::new("src/utils"), &fs);
    assert_eq!(result, Some("src/utils/index.ts".into()));
}

#[test]
fn vfs_probe_extensions_exact_ts() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "");

    let result = probe_extensions(Path::new("src/utils.ts"), &fs);
    assert_eq!(result, Some("src/utils.ts".into()));
}

#[test]
fn vfs_probe_extensions_js_remap() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "");

    let result = probe_extensions(Path::new("src/utils.js"), &fs);
    assert_eq!(result, Some("src/utils.ts".into()));
}

#[test]
fn vfs_probe_extensions_not_found() {
    let fs = MemoryFs::new();
    let result = probe_extensions(Path::new("src/nonexistent"), &fs);
    assert_eq!(result, None);
}

// ============================================================
// VFS-004: PackageJson::from_path with MemoryFs
// ============================================================

#[test]
fn vfs_package_json_from_path() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "packages/core/package.json",
        r#"{ "name": "@scope/core", "main": "src/index.ts" }"#,
    );

    let pkg = PackageJson::from_path(Path::new("packages/core/package.json"), &fs).unwrap();
    assert_eq!(pkg.name.as_deref(), Some("@scope/core"));
    assert_eq!(pkg.main.as_deref(), Some("src/index.ts"));
}

#[test]
fn vfs_package_json_missing_file() {
    let fs = MemoryFs::new();
    let result = PackageJson::from_path(Path::new("nonexistent/package.json"), &fs);
    assert!(result.is_err());
}

#[test]
fn vfs_package_json_invalid_json() {
    let mut fs = MemoryFs::new();
    fs.add_file("package.json", "not valid json");

    let result = PackageJson::from_path(Path::new("package.json"), &fs);
    assert!(result.is_err());
}

// ============================================================
// VFS-005: TypeScriptResolver with MemoryFs
// ============================================================

#[test]
fn vfs_resolver_relative_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("src/utils.ts", "export const x = 1;");
    fs.add_file("src/main.ts", "");

    let topology = WorkspaceTopology::new("".into(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let result = resolver
        .resolve("./utils", Path::new("src/main.ts"), &mut interner, &fs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("src/utils.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn vfs_resolver_workspace_package() {
    let mut fs = MemoryFs::new();
    fs.add_file("packages/server/src/index.ts", "export const s = {};");
    fs.add_file("apps/web/src/main.ts", "");

    let topology = WorkspaceTopology::new(
        "".into(),
        vec![WorkspacePackage {
            name: "@scope/server".to_string(),
            path: "packages/server".into(),
            main_entry: Some("src/index.ts".to_string()),
            source_entry: Some("src/index.ts".to_string()),
        }],
    );
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let result = resolver
        .resolve(
            "@scope/server",
            Path::new("apps/web/src/main.ts"),
            &mut interner,
            &fs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, Path::new("packages/server/src/index.ts"));
        }
        other => panic!("expected Source, got {:?}", other),
    }
}

#[test]
fn vfs_resolver_external_package() {
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::new("".into(), vec![]);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let result = resolver
        .resolve("zod", Path::new("src/main.ts"), &mut interner, &fs)
        .unwrap();

    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "zod".to_string()
        }
    );
}

#[test]
fn vfs_probe_source_entry_with_memoryfs() {
    let mut fs = MemoryFs::new();
    fs.add_file("packages/core/src/index.ts", "");

    let result = probe_source_entry(Path::new("packages/core"), &fs);
    assert_eq!(result.as_deref(), Some("src/index.ts"));
}

#[test]
fn vfs_probe_source_entry_not_found() {
    let fs = MemoryFs::new();
    let result = probe_source_entry(Path::new("packages/empty"), &fs);
    assert_eq!(result, None);
}
