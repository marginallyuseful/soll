use filescope_core::vfs::OsFs;
use filescope_core::workspace::{WorkspacePackage, WorkspaceTopology};
use filescope_core::Interner;
use filescope_resolver::types::{PackageJson, Resolve, ResolvedModule};
use filescope_resolver::typescript::TypeScriptResolver;
use std::fs;
use tempfile::tempdir;

// -- DAR-003: Source-aware subpath export resolution --

#[test]
fn workspace_subpath_source_prefers_types_condition() {
    // Subpath export with a direct "types" condition should resolve to the
    // source (types) path, not the dist path.
    // { "./adapters/fetch": { "types": "./src/adapters/fetch.d.ts", "import": "./dist/adapters/fetch.mjs" } }
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("src/adapters")).unwrap();
    fs::write(
        pkg_dir.join("src/adapters/fetch.d.ts"),
        "export declare function handler(): void;",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{
            "name": "@trpc/server",
            "exports": {
                ".": { "types": "./src/index.d.ts", "import": "./dist/index.mjs" },
                "./adapters/fetch": { "types": "./src/adapters/fetch.d.ts", "import": "./dist/adapters/fetch.mjs" }
            }
        }"#,
    )
    .unwrap();

    // Also create a source entry file so root resolution works
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(pkg_dir.join("src/index.d.ts"), "export {}").unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: None,
        source_entry: Some("src/index.d.ts".to_string()),
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from_file = dir.path().join("packages/client/src/index.ts");
    let result = resolver
        .resolve(
            "@trpc/server/adapters/fetch",
            &from_file,
            &mut interner,
            &OsFs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, pkg_dir.join("src/adapters/fetch.d.ts"));
        }
        ResolvedModule::External { .. } => {
            panic!("expected Source resolution, got External");
        }
    }
}

#[test]
fn workspace_subpath_source_plain_string_falls_through_without_types() {
    // Subpath export with a plain string value (no "types" condition) resolves
    // through general export resolution. When the export points to a JS dist
    // file, extension probing remaps JS->TS. If no TS counterpart exists,
    // the import falls through to filesystem probing or External.
    // This verifies that types-only lookup correctly returns None for plain strings.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("dist/adapters")).unwrap();
    // Create a .ts file that the JS remap will find
    fs::write(
        pkg_dir.join("dist/adapters/fetch.ts"),
        "export function handler() {}",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{
            "name": "@trpc/server",
            "exports": {
                ".": "./dist/index.mjs",
                "./adapters/fetch": "./dist/adapters/fetch.js"
            }
        }"#,
    )
    .unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: None,
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from_file = dir.path().join("packages/client/src/index.ts");
    let result = resolver
        .resolve(
            "@trpc/server/adapters/fetch",
            &from_file,
            &mut interner,
            &OsFs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            // General export returns ./dist/adapters/fetch.js, JS->TS remap finds .ts
            assert_eq!(path, pkg_dir.join("dist/adapters/fetch.ts"));
        }
        ResolvedModule::External { .. } => {
            panic!("expected Source resolution via JS->TS remap, got External");
        }
    }
}

#[test]
fn workspace_subpath_source_nested_import_types() {
    // Subpath export with nested import → types condition should resolve to
    // the source (types) path.
    // { "./utils": { "import": { "types": "./src/utils.d.ts", "default": "./dist/utils.mjs" } } }
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(
        pkg_dir.join("src/utils.d.ts"),
        "export declare function util(): void;",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{
            "name": "@trpc/server",
            "exports": {
                ".": "./dist/index.mjs",
                "./utils": { "import": { "types": "./src/utils.d.ts", "default": "./dist/utils.mjs" } }
            }
        }"#,
    )
    .unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: None,
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from_file = dir.path().join("packages/client/src/index.ts");
    let result = resolver
        .resolve("@trpc/server/utils", &from_file, &mut interner, &OsFs)
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, pkg_dir.join("src/utils.d.ts"));
        }
        ResolvedModule::External { .. } => {
            panic!("expected Source resolution, got External");
        }
    }
}

#[test]
fn workspace_subpath_source_filesystem_fallback_still_works() {
    // When exports don't match the subpath, filesystem probing should still work.
    let dir = tempdir().unwrap();
    let pkg_dir = dir.path().join("packages/server");
    fs::create_dir_all(pkg_dir.join("adapters")).unwrap();
    fs::write(
        pkg_dir.join("adapters/fetch.ts"),
        "export function handler() {}",
    )
    .unwrap();
    fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "@trpc/server" }"#,
    )
    .unwrap();

    let root = dir.path().to_path_buf();
    let packages = vec![WorkspacePackage {
        name: "@trpc/server".to_string(),
        path: pkg_dir.clone(),
        main_entry: None,
        source_entry: None,
    }];
    let topology = WorkspaceTopology::new(root, packages);
    let resolver = TypeScriptResolver::new(topology);
    let mut interner = Interner::new();

    let from_file = dir.path().join("packages/client/src/index.ts");
    let result = resolver
        .resolve(
            "@trpc/server/adapters/fetch",
            &from_file,
            &mut interner,
            &OsFs,
        )
        .unwrap();

    match result {
        ResolvedModule::Source { path, .. } => {
            assert_eq!(path, pkg_dir.join("adapters/fetch.ts"));
        }
        ResolvedModule::External { .. } => {
            panic!("expected Source resolution via filesystem fallback, got External");
        }
    }
}

#[test]
fn workspace_subpath_source_resolve_export_types_only_method() {
    // PackageJson::resolve_export_types_only() should return only the types
    // condition value for a given subpath, not the general export.
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    fs::write(
        &pkg_path,
        r#"{
            "exports": {
                "./adapters/fetch": { "types": "./src/adapters/fetch.d.ts", "import": "./dist/adapters/fetch.mjs" },
                "./utils": { "import": "./dist/utils.mjs" }
            }
        }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();

    // Subpath with types condition → returns types path
    assert_eq!(
        pkg.resolve_export_types_only("./adapters/fetch"),
        Some("./src/adapters/fetch.d.ts".to_string())
    );

    // Subpath without types condition → returns None
    assert_eq!(pkg.resolve_export_types_only("./utils"), None);
}
