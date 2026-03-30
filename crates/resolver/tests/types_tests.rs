use filescope_core::vfs::OsFs;
use filescope_core::{Diagnostic, ErrorCode, FileId, Interner};
use filescope_resolver::types::{ExportsField, PackageJson, Resolve, ResolvedModule};
use std::path::{Path, PathBuf};

// -- ResolvedModule --

#[test]
fn resolver_types_resolved_module_source_equality() {
    let mut interner = Interner::new();
    let id_a = FileId::new(interner.intern("src/foo.ts"));
    let id_b = FileId::new(interner.intern("src/foo.ts"));
    let a = ResolvedModule::Source {
        file_id: id_a,
        path: PathBuf::from("src/foo.ts"),
    };
    let b = ResolvedModule::Source {
        file_id: id_b,
        path: PathBuf::from("src/foo.ts"),
    };
    assert_eq!(a, b);
}

#[test]
fn resolver_types_resolved_module_external_equality() {
    let a = ResolvedModule::External {
        package_name: "react".to_string(),
    };
    let b = ResolvedModule::External {
        package_name: "react".to_string(),
    };
    assert_eq!(a, b);
}

#[test]
fn resolver_types_resolved_module_source_vs_external() {
    let mut interner = Interner::new();
    let id = FileId::new(interner.intern("src/foo.ts"));
    let source = ResolvedModule::Source {
        file_id: id,
        path: PathBuf::from("src/foo.ts"),
    };
    let external = ResolvedModule::External {
        package_name: "react".to_string(),
    };
    assert_ne!(source, external);
}

// -- PackageJson --

#[test]
fn resolver_types_package_json_from_path_valid() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{
            "name": "@scope/logger",
            "main": "src/index.ts",
            "dependencies": { "zod": "^3.0.0" },
            "devDependencies": { "jest": "^29.0.0" }
        }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.name.as_deref(), Some("@scope/logger"));
    assert_eq!(pkg.main.as_deref(), Some("src/index.ts"));
    assert!(pkg.exports.is_none());
    assert_eq!(pkg.dependencies.get("zod").unwrap(), "^3.0.0");
    assert_eq!(pkg.dev_dependencies.get("jest").unwrap(), "^29.0.0");
}

#[test]
fn resolver_types_package_json_from_path_minimal() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{}"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(pkg.name.is_none());
    assert!(pkg.main.is_none());
    assert!(pkg.exports.is_none());
    assert!(pkg.dependencies.is_empty());
    assert!(pkg.dev_dependencies.is_empty());
}

#[test]
fn resolver_types_package_json_from_path_missing_file() {
    let result = PackageJson::from_path(Path::new("/nonexistent/package.json"), &OsFs);
    assert!(result.is_err());
    let diag = result.unwrap_err();
    assert_eq!(diag.code, ErrorCode::IoError);
}

#[test]
fn resolver_types_package_json_from_path_malformed_json() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, "not json").unwrap();
    let result = PackageJson::from_path(&pkg_path, &OsFs);
    assert!(result.is_err());
    let diag = result.unwrap_err();
    assert_eq!(diag.code, ErrorCode::MalformedPackageJson);
}

// -- ExportsField --

#[test]
fn resolver_types_exports_field_string() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": "./dist/index.js" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    match pkg.exports.unwrap() {
        ExportsField::String(s) => assert_eq!(s, "./dist/index.js"),
        other => panic!("expected String, got {:?}", other),
    }
}

#[test]
fn resolver_types_exports_field_map() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { ".": "./dist/index.js", "./utils": "./dist/utils.js" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    match pkg.exports.unwrap() {
        ExportsField::Map(map) => {
            assert_eq!(map.len(), 2);
            match map.get(".").unwrap() {
                ExportsField::String(s) => assert_eq!(s, "./dist/index.js"),
                other => panic!("expected String, got {:?}", other),
            }
        }
        other => panic!("expected Map, got {:?}", other),
    }
}

#[test]
fn resolver_types_exports_field_conditional() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "import": "./dist/esm/index.js", "require": "./dist/cjs/index.js" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    match pkg.exports.unwrap() {
        ExportsField::Map(map) => match map.get(".").unwrap() {
            ExportsField::Map(cond) => match cond.get("import").unwrap() {
                ExportsField::String(s) => assert_eq!(s, "./dist/esm/index.js"),
                other => panic!("expected String, got {:?}", other),
            },
            other => panic!("expected nested Map, got {:?}", other),
        },
        other => panic!("expected Map, got {:?}", other),
    }
}

#[test]
fn resolver_types_exports_field_array() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": ["./dist/a.js", "./dist/b.js"] }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    match pkg.exports.unwrap() {
        ExportsField::Array(arr) => {
            assert_eq!(arr.len(), 2);
            match &arr[0] {
                ExportsField::String(s) => assert_eq!(s, "./dist/a.js"),
                other => panic!("expected String, got {:?}", other),
            }
        }
        other => panic!("expected Array, got {:?}", other),
    }
}

// -- Resolve trait --

/// A trivial resolver that always returns External, used to verify the trait is object-safe.
struct AlwaysExternalResolver;

impl Resolve for AlwaysExternalResolver {
    fn resolve(
        &self,
        specifier: &str,
        _from_file: &Path,
        _interner: &mut Interner,
        _vfs: &dyn filescope_core::vfs::Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        Ok(ResolvedModule::External {
            package_name: specifier.to_string(),
        })
    }
}

#[test]
fn resolver_types_resolve_trait_is_object_safe() {
    let resolver: Box<dyn Resolve> = Box::new(AlwaysExternalResolver);
    let mut interner = Interner::new();
    let result = resolver
        .resolve("react", Path::new("src/app.ts"), &mut interner, &OsFs)
        .unwrap();
    assert_eq!(
        result,
        ResolvedModule::External {
            package_name: "react".to_string()
        }
    );
}

// -- PackageJson with workspace dependencies --

#[test]
fn resolver_types_package_json_workspace_protocol() {
    let dir = tempfile::tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{
            "name": "@scope/app",
            "dependencies": {
                "@scope/logger": "workspace:*",
                "@scope/env-config": "workspace:^",
                "zod": "^3.0.0"
            }
        }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.dependencies.get("@scope/logger").unwrap(),
        "workspace:*"
    );
    assert_eq!(
        pkg.dependencies.get("@scope/env-config").unwrap(),
        "workspace:^"
    );
    assert_eq!(pkg.dependencies.get("zod").unwrap(), "^3.0.0");
}
