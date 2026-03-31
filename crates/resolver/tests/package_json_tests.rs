use filescope_core::vfs::MemoryFs;
use filescope_resolver::types::PackageJson;
use std::path::Path;

// -- entry_point --

#[test]
fn package_json_entry_point_from_main() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "main": "src/index.ts" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn package_json_entry_point_from_exports_dot() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": "./dist/index.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.entry_point(), Some("./dist/index.js".to_string()));
}

#[test]
fn package_json_entry_point_exports_string() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "exports": "./lib/main.js" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.entry_point(), Some("./lib/main.js".to_string()));
}

#[test]
fn package_json_entry_point_main_preferred_over_exports() {
    // When both main and exports exist, main is preferred (simpler and matches target repo).
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "main": "src/index.ts", "exports": { ".": "./dist/index.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.entry_point(), Some("src/index.ts".to_string()));
}

#[test]
fn package_json_entry_point_none() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "name": "foo" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.entry_point(), None);
}

// -- resolve_export --

#[test]
fn package_json_resolve_export_dot_string() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": "./dist/index.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("."), Some("./dist/index.js".to_string()));
}

#[test]
fn package_json_resolve_export_subpath() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": "./dist/index.js", "./utils": "./dist/utils.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("./utils"),
        Some("./dist/utils.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_conditional_import() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "import": "./dist/esm.js", "require": "./dist/cjs.js", "default": "./dist/default.js" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    // Should resolve using import condition first, then default.
    assert_eq!(pkg.resolve_export("."), Some("./dist/esm.js".to_string()));
}

#[test]
fn package_json_resolve_export_conditional_default_fallback() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": { "require": "./dist/cjs.js", "default": "./dist/default.js" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("."),
        Some("./dist/default.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_string_only() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "exports": "./lib/main.js" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("."), Some("./lib/main.js".to_string()));
}

#[test]
fn package_json_resolve_export_no_exports() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "name": "foo" }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("."), None);
}

#[test]
fn package_json_resolve_export_missing_subpath() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { ".": "./dist/index.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("./nonexistent"), None);
}

// -- resolve_export wildcard patterns --

#[test]
fn package_json_resolve_export_wildcard_simple() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./*": "./src/*.ts" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("./Chat"),
        Some("./src/Chat.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_nested() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./features/*": "./src/features/*.ts" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("./features/auth"),
        Some("./src/features/auth.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_exact_beats_wildcard() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./*": "./src/*.ts", "./utils": "./dist/utils.js" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("./utils"),
        Some("./dist/utils.js".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_conditional() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./*": { "types": "./src/*.ts", "import": "./dist/*.mjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export("./Chat"),
        Some("./src/Chat.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_no_match() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./features/*": "./src/features/*.ts" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("./other/thing"), None);
}

#[test]
fn package_json_resolve_export_types_only_wildcard() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./*": { "types": "./src/*.d.ts", "import": "./dist/*.mjs" } } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(
        pkg.resolve_export_types_only("./Chat"),
        Some("./src/Chat.d.ts".to_string())
    );
}

#[test]
fn package_json_resolve_export_wildcard_null_exclusion() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "exports": { "./internal/*": null, "./*": "./src/*.ts" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert_eq!(pkg.resolve_export("./internal/secret"), None);
}

// -- is_workspace_dep --

#[test]
fn package_json_is_workspace_dep_star() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "dependencies": { "@scope/logger": "workspace:*" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/logger"));
}

#[test]
fn package_json_is_workspace_dep_caret() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "dependencies": { "@scope/utils": "workspace:^" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/utils"));
}

#[test]
fn package_json_is_workspace_dep_tilde() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "dependencies": { "@scope/lib": "workspace:~" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/lib"));
}

#[test]
fn package_json_is_workspace_dep_not_workspace() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "dependencies": { "zod": "^3.0.0" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(!pkg.is_workspace_dep("zod"));
}

#[test]
fn package_json_is_workspace_dep_in_dev_deps() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/package.json",
        r#"{ "devDependencies": { "@scope/test-utils": "workspace:*" } }"#,
    );
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(pkg.is_workspace_dep("@scope/test-utils"));
}

#[test]
fn package_json_is_workspace_dep_missing() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", r#"{ "dependencies": {} }"#);
    let pkg = PackageJson::from_path(Path::new("project/package.json"), &fs).unwrap();
    assert!(!pkg.is_workspace_dep("nonexistent"));
}
