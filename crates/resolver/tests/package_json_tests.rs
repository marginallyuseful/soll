use filescope_core::vfs::OsFs;
use filescope_resolver::types::PackageJson;
use tempfile::tempdir;

// -- entry_point --

#[test]
fn package_json_entry_point_from_main() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "main": "src/index.ts" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn package_json_entry_point_from_exports_dot() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": { ".": "./dist/index.js" } }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.entry_point(), Some("./dist/index.js".to_string()));
}

#[test]
fn package_json_entry_point_exports_string() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": "./lib/main.js" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.entry_point(), Some("./lib/main.js".to_string()));
}

#[test]
fn package_json_entry_point_main_preferred_over_exports() {
    // When both main and exports exist, main is preferred (simpler and matches target repo).
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "main": "src/index.ts", "exports": { ".": "./dist/index.js" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn package_json_entry_point_none() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "name": "foo" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.entry_point(), None);
}

// -- resolve_export --

#[test]
fn package_json_resolve_export_dot_string() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": { ".": "./dist/index.js" } }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("."), Some("./dist/index.js".to_string()));
}

#[test]
fn package_json_resolve_export_subpath() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { ".": "./dist/index.js", "./utils": "./dist/utils.js" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("./utils"),
        Some("./dist/utils.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_conditional_import() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "import": "./dist/esm.js", "require": "./dist/cjs.js", "default": "./dist/default.js" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    // Should resolve using import condition first, then default.
    assert_eq!(pkg.resolve_export("."), Some("./dist/esm.js".to_string()));
}

#[test]
fn package_json_resolve_export_conditional_default_fallback() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { ".": { "require": "./dist/cjs.js", "default": "./dist/default.js" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("."),
        Some("./dist/default.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_string_only() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": "./lib/main.js" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("."), Some("./lib/main.js".to_string()));
}

#[test]
fn package_json_resolve_export_no_exports() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "name": "foo" }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("."), None);
}

#[test]
fn package_json_resolve_export_missing_subpath() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": { ".": "./dist/index.js" } }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("./nonexistent"), None);
}

// -- resolve_export wildcard patterns --

#[test]
fn package_json_resolve_export_wildcard_simple() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "exports": { "./*": "./src/*.ts" } }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("./Chat"),
        Some("./src/Chat.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_nested() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./features/*": "./src/features/*.ts" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("./features/auth"),
        Some("./src/features/auth.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_exact_beats_wildcard() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./*": "./src/*.ts", "./utils": "./dist/utils.js" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("./utils"),
        Some("./dist/utils.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_conditional() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./*": { "types": "./src/*.ts", "import": "./dist/*.mjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export("./Chat"),
        Some("./src/Chat.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_no_match() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./features/*": "./src/features/*.ts" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("./other/thing"), None);
}

#[test]
fn package_json_resolve_export_types_only_wildcard() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./*": { "types": "./src/*.d.ts", "import": "./dist/*.mjs" } } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(
        pkg.resolve_export_types_only("./Chat"),
        Some("./src/Chat.d.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_null_exclusion() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "exports": { "./internal/*": null, "./*": "./src/*.ts" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert_eq!(pkg.resolve_export("./internal/secret"), None);
}

// -- is_workspace_dep --

#[test]
fn package_json_is_workspace_dep_star() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "dependencies": { "@scope/logger": "workspace:*" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/logger"));
}

#[test]
fn package_json_is_workspace_dep_caret() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "dependencies": { "@scope/utils": "workspace:^" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/utils"));
}

#[test]
fn package_json_is_workspace_dep_tilde() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "dependencies": { "@scope/lib": "workspace:~" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/lib"));
}

#[test]
fn package_json_is_workspace_dep_not_workspace() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "dependencies": { "zod": "^3.0.0" } }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(!pkg.is_workspace_dep("zod"));
}

#[test]
fn package_json_is_workspace_dep_in_dev_deps() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(
        &pkg_path,
        r#"{ "devDependencies": { "@scope/test-utils": "workspace:*" } }"#,
    )
    .unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/test-utils"));
}

#[test]
fn package_json_is_workspace_dep_missing() {
    let dir = tempdir().unwrap();
    let pkg_path = dir.path().join("package.json");
    std::fs::write(&pkg_path, r#"{ "dependencies": {} }"#).unwrap();
    let pkg = PackageJson::from_path(&pkg_path, &OsFs).unwrap();
    assert!(!pkg.is_workspace_dep("nonexistent"));
}
