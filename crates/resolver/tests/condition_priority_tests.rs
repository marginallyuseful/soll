//! Tests for expanded CONDITION_PRIORITY and imports field on PackageJson.
//!
//! Covers the condition priority expansion from `["types", "import", "default"]`
//! to `["types", "import", "module-sync", "node", "default", "require"]` and
//! the new `imports` field parsing and resolution methods.

mod condition_priority {
    use std::collections::HashMap;
    use std::path::Path;

    use soll_core::MemoryFs;
    use soll_resolver::types::{ExportsField, PackageJson};

    fn make_pkg_with_exports(exports: ExportsField) -> PackageJson {
        PackageJson {
            name: None,
            main: None,
            types: None,
            exports: Some(exports),
            imports: None,
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        }
    }

    // --- Condition priority: node condition recognized ---

    #[test]
    fn node_condition_in_exports_resolves() {
        let mut inner = HashMap::new();
        inner.insert(
            "node".to_string(),
            ExportsField::String("./src/node.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(inner));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("."),
            Some("./src/node.ts".to_string()),
            "node condition should be recognized"
        );
    }

    #[test]
    fn nested_node_import_resolves_over_default() {
        // { ".": { "node": { "import": "./src/node-esm.ts" }, "default": "./src/fallback.ts" } }
        let mut node_inner = HashMap::new();
        node_inner.insert(
            "import".to_string(),
            ExportsField::String("./src/node-esm.ts".to_string()),
        );
        let mut conditions = HashMap::new();
        conditions.insert("node".to_string(), ExportsField::Map(node_inner));
        conditions.insert(
            "default".to_string(),
            ExportsField::String("./src/fallback.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(conditions));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        // "import" > "node" in priority, but "import" is nested under "node",
        // so the walker should find "node" first (it's a top-level condition),
        // then recurse into it and find "import" → "./src/node-esm.ts"
        assert_eq!(
            pkg.resolve_export("."),
            Some("./src/node-esm.ts".to_string()),
            "nested node.import should resolve over bare default"
        );
    }

    #[test]
    fn require_condition_resolves_as_last_resort() {
        let mut inner = HashMap::new();
        inner.insert(
            "require".to_string(),
            ExportsField::String("./src/cjs.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(inner));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("."),
            Some("./src/cjs.ts".to_string()),
            "require condition should be recognized as last resort"
        );
    }

    #[test]
    fn module_sync_condition_resolves() {
        let mut inner = HashMap::new();
        inner.insert(
            "module-sync".to_string(),
            ExportsField::String("./src/sync.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(inner));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("."),
            Some("./src/sync.ts".to_string()),
            "module-sync condition should be recognized"
        );
    }

    #[test]
    fn types_beats_import_beats_node_beats_default() {
        let mut inner = HashMap::new();
        inner.insert(
            "default".to_string(),
            ExportsField::String("./default.ts".to_string()),
        );
        inner.insert(
            "node".to_string(),
            ExportsField::String("./node.ts".to_string()),
        );
        inner.insert(
            "import".to_string(),
            ExportsField::String("./import.ts".to_string()),
        );
        inner.insert(
            "types".to_string(),
            ExportsField::String("./types.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(inner));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("."),
            Some("./types.ts".to_string()),
            "types should win over import, node, default"
        );
    }

    #[test]
    fn import_beats_module_sync_beats_node() {
        let mut inner = HashMap::new();
        inner.insert(
            "node".to_string(),
            ExportsField::String("./node.ts".to_string()),
        );
        inner.insert(
            "module-sync".to_string(),
            ExportsField::String("./sync.ts".to_string()),
        );
        inner.insert(
            "import".to_string(),
            ExportsField::String("./import.ts".to_string()),
        );
        let mut map = HashMap::new();
        map.insert(".".to_string(), ExportsField::Map(inner));
        let pkg = make_pkg_with_exports(ExportsField::Map(map));
        assert_eq!(
            pkg.resolve_export("."),
            Some("./import.ts".to_string()),
            "import should win over module-sync and node"
        );
    }

    // --- imports field parsing ---

    #[test]
    fn from_path_parses_imports_field() {
        let mut fs = MemoryFs::new();
        fs.add_file(
            "/project/package.json",
            r##"{ "imports": { "#db": "./src/db.ts" } }"##,
        );
        let pkg = PackageJson::from_path(Path::new("/project/package.json"), &fs).unwrap();
        assert!(pkg.imports.is_some(), "imports field should be parsed");
    }

    #[test]
    fn from_path_without_imports_field_has_none() {
        let mut fs = MemoryFs::new();
        fs.add_file("/project/package.json", r#"{ "name": "test" }"#);
        let pkg = PackageJson::from_path(Path::new("/project/package.json"), &fs).unwrap();
        assert!(pkg.imports.is_none(), "imports should be None when absent");
    }

    // --- resolve_import ---

    #[test]
    fn resolve_import_simple_string() {
        let mut imports_map = HashMap::new();
        imports_map.insert(
            "#db".to_string(),
            ExportsField::String("./src/db.ts".to_string()),
        );
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(pkg.resolve_import("#db"), Some("./src/db.ts".to_string()),);
    }

    #[test]
    fn resolve_import_wildcard_pattern() {
        let mut imports_map = HashMap::new();
        imports_map.insert(
            "#utils/*".to_string(),
            ExportsField::String("./src/utils/*.ts".to_string()),
        );
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import("#utils/format"),
            Some("./src/utils/format.ts".to_string()),
        );
    }

    #[test]
    fn resolve_import_conditional() {
        let mut conditions = HashMap::new();
        conditions.insert(
            "types".to_string(),
            ExportsField::String("./src/db.d.ts".to_string()),
        );
        conditions.insert(
            "import".to_string(),
            ExportsField::String("./dist/db.js".to_string()),
        );
        let mut imports_map = HashMap::new();
        imports_map.insert("#db".to_string(), ExportsField::Map(conditions));
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import("#db"),
            Some("./src/db.d.ts".to_string()),
            "types condition should win"
        );
    }

    #[test]
    fn resolve_import_null_exclusion() {
        let mut imports_map = HashMap::new();
        imports_map.insert("#internal/*".to_string(), ExportsField::Null);
        imports_map.insert(
            "#public/*".to_string(),
            ExportsField::String("./src/public/*.ts".to_string()),
        );
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import("#internal/secret"),
            None,
            "null exclusion should block resolution"
        );
        assert_eq!(
            pkg.resolve_import("#public/api"),
            Some("./src/public/api.ts".to_string()),
        );
    }

    #[test]
    fn resolve_import_no_match_returns_none() {
        let mut imports_map = HashMap::new();
        imports_map.insert(
            "#db".to_string(),
            ExportsField::String("./src/db.ts".to_string()),
        );
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import("#unknown"),
            None,
            "unmatched specifier should return None"
        );
    }

    #[test]
    fn resolve_import_no_imports_field_returns_none() {
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: None,
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import("#db"),
            None,
            "missing imports field should return None"
        );
    }

    // --- resolve_import_types_only ---

    #[test]
    fn resolve_import_types_only_prefers_types() {
        let mut conditions = HashMap::new();
        conditions.insert(
            "types".to_string(),
            ExportsField::String("./src/db.d.ts".to_string()),
        );
        conditions.insert(
            "import".to_string(),
            ExportsField::String("./dist/db.js".to_string()),
        );
        let mut imports_map = HashMap::new();
        imports_map.insert("#db".to_string(), ExportsField::Map(conditions));
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import_types_only("#db"),
            Some("./src/db.d.ts".to_string()),
        );
    }

    #[test]
    fn resolve_import_types_only_returns_none_without_types() {
        let mut conditions = HashMap::new();
        conditions.insert(
            "import".to_string(),
            ExportsField::String("./dist/db.js".to_string()),
        );
        let mut imports_map = HashMap::new();
        imports_map.insert("#db".to_string(), ExportsField::Map(conditions));
        let pkg = PackageJson {
            name: None,
            main: None,
            types: None,
            exports: None,
            imports: Some(ExportsField::Map(imports_map)),
            dependencies: HashMap::new(),
            dev_dependencies: HashMap::new(),
        };
        assert_eq!(
            pkg.resolve_import_types_only("#db"),
            None,
            "should return None when no types condition exists"
        );
    }
}
