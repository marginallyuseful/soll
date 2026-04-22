//! Tests for RustParser — tree-sitter-rust based use declaration extraction.
//!
//! These tests define the correctness contract for Rust source file parsing.
//! RustParser extracts flat `use` declarations and annotates each import with
//! its `rust.kind` (CrateRelative, SuperRelative, SelfRelative, ExternCrate).

use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::RustParser;

/// Local typed key matching the parser's private `RUST_KIND` constant.
const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

fn parse_rust(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = RustParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

mod rust_use {
    use super::*;

    // --- LanguageParser trait compliance ---

    #[test]
    fn handles_rust_language() {
        let parser = RustParser::new();
        assert_eq!(parser.languages(), &[Language::Rust]);
    }

    #[test]
    fn does_not_handle_typescript() {
        let parser = RustParser::new();
        assert!(!parser.languages().contains(&Language::TypeScript));
    }

    #[test]
    fn implements_debug() {
        let parser = RustParser::new();
        let debug = format!("{:?}", parser);
        assert!(debug.contains("RustParser"));
    }

    #[test]
    fn is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<RustParser>();
    }

    #[test]
    fn default_works() {
        let parser = RustParser::default();
        assert_eq!(parser.languages(), &[Language::Rust]);
    }

    // --- Empty / no-import files ---

    #[test]
    fn empty_file_produces_no_imports() {
        let (parsed, _, diagnostics) = parse_rust("");
        assert_eq!(parsed.imports.len(), 0);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn file_with_only_struct_produces_no_imports() {
        let source = "pub struct Foo {}";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 0);
    }

    // --- ExternCrate (bare external crate path, no prefix) ---

    #[test]
    fn extern_crate_single_segment() {
        let source = "use serde;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "serde");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["serde"], "ExternCrate");
    }

    #[test]
    fn extern_crate_multi_segment() {
        let source = "use serde::Serialize;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "serde::Serialize"
        );

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["serde::Serialize"], "ExternCrate");
    }

    // --- CrateRelative ---

    #[test]
    fn crate_relative_single_segment() {
        // `use crate::foo;` — path after prefix is just "foo"
        let source = "use crate::foo;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "foo");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "CrateRelative");
    }

    #[test]
    fn crate_relative_multi_segment() {
        let source = "use crate::foo::Bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "foo::Bar");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo::Bar"], "CrateRelative");
    }

    // --- SuperRelative ---

    #[test]
    fn super_relative_single_segment() {
        let source = "use super::util;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "util");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["util"], "SuperRelative");
    }

    #[test]
    fn super_relative_multi_segment() {
        let source = "use super::helpers::Formatter;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "helpers::Formatter"
        );

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["helpers::Formatter"], "SuperRelative");
    }

    // --- SelfRelative ---

    #[test]
    fn self_relative_single_segment() {
        let source = "use self::helper;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "helper");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["helper"], "SelfRelative");
    }

    #[test]
    fn self_relative_multi_segment() {
        let source = "use self::types::Foo;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "types::Foo");

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["types::Foo"], "SelfRelative");
    }

    // --- Aliases (use X as Y) ---

    #[test]
    fn extern_crate_alias() {
        // `use serde::Serialize as S;` — specifier is "serde::Serialize", local name is "S"
        let source = "use serde::Serialize as S;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "serde::Serialize"
        );

        // The alias introduces a single ImportedName
        assert_eq!(parsed.imports[0].names.len(), 1);
        assert_eq!(parsed.imports[0].names[0].local.resolve(&interner), "S");
        assert_eq!(
            parsed.imports[0].names[0].imported.resolve(&interner),
            "Serialize"
        );

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["serde::Serialize"], "ExternCrate");
    }

    #[test]
    fn crate_relative_alias() {
        let source = "use crate::foo::Bar as MyBar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "foo::Bar");
        assert_eq!(parsed.imports[0].names.len(), 1);
        assert_eq!(parsed.imports[0].names[0].local.resolve(&interner), "MyBar");
        assert_eq!(
            parsed.imports[0].names[0].imported.resolve(&interner),
            "Bar"
        );

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo::Bar"], "CrateRelative");
    }

    // --- is_type_only and is_side_effect are always false ---

    #[test]
    fn is_type_only_always_false() {
        let source = "use serde::Serialize;";
        let (parsed, _, _) = parse_rust(source);
        assert!(!parsed.imports[0].is_type_only);
    }

    #[test]
    fn is_side_effect_always_false() {
        let source = "use serde::Serialize;";
        let (parsed, _, _) = parse_rust(source);
        assert!(!parsed.imports[0].is_side_effect);
    }

    // --- Rust has no exports ---

    #[test]
    fn rust_has_no_exports() {
        let source = "pub fn foo() {}";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.exports.len(), 0);
    }

    // --- Rust has no dynamic imports ---

    #[test]
    fn rust_has_no_dynamic_imports() {
        let source = "use serde::Serialize;";
        let (parsed, _, _) = parse_rust(source);
        assert!(!parsed.imports.iter().any(|i| i.is_dynamic));
    }

    // --- Multiple use declarations ---

    #[test]
    fn multiple_use_declarations() {
        let source = r#"
use std::collections::HashMap;
use crate::types::Foo;
use super::helpers::Bar;
"#;
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 3);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"std::collections::HashMap"));
        assert!(specs.contains(&"types::Foo"));
        assert!(specs.contains(&"helpers::Bar"));

        let kinds: HashMap<String, String> = parsed.annotations.get_typed(&RUST_KIND).unwrap();
        assert_eq!(kinds["std::collections::HashMap"], "ExternCrate");
        assert_eq!(kinds["types::Foo"], "CrateRelative");
        assert_eq!(kinds["helpers::Bar"], "SuperRelative");
    }

    // --- Nested use trees (use_list) are flattened (RUST-003) ---

    #[test]
    fn nested_use_list_produces_imports() {
        // RUST-003 implements nested use tree flattening.
        // `use std::{collections::HashMap, fmt::Write}` yields 2 imports.
        let source = "use std::{collections::HashMap, fmt::Write};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);
        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"std::collections::HashMap"));
        assert!(specs.contains(&"std::fmt::Write"));
    }

    // --- Wildcard imports produce an ImportRecord (RUST-003) ---

    #[test]
    fn wildcard_import_produces_import() {
        // RUST-003 implements wildcard flattening.
        let source = "use std::io::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "std::io");
        assert_eq!(parsed.imports[0].namespace.unwrap().resolve(&interner), "*");
    }
}
