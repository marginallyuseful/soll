//! Tests for RustParser — mod declarations, extern crate, and pub use exports (RUST-004).
//!
//! Verifies that `RustParser` correctly extracts:
//! - `mod foo;` file-based module declarations as ImportRecords with kind ModDeclaration
//!   and `is_side_effect = true`.
//! - Inline `mod foo { ... }` blocks are NOT extracted (no ImportRecord emitted).
//! - `extern crate` declarations as ImportRecords with kind ExternCrateDecl.
//! - `pub use` re-exports as ExportRecords alongside their existing ImportRecords.
//! - `pub mod` declarations produce an ImportRecord (ModDeclaration) AND an ExportRecord.

use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::{ParsedFile, RustParser};

/// Local typed key matching the parser's private `RUST_KIND` constant.
const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

fn parse_rust(source: &str) -> (ParsedFile, Interner, DiagnosticBag) {
    let parser = RustParser::new();
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/lib.rs".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

mod rust_mod {
    use super::*;

    // -----------------------------------------------------------------------
    // mod foo; — file-based module declarations
    // -----------------------------------------------------------------------

    /// `mod foo;` produces one ImportRecord with specifier "foo",
    /// rust.kind["foo"] = "ModDeclaration", and is_side_effect = true.
    #[test]
    fn mod_declaration_produces_import() {
        let source = "mod foo;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1, "expected one import for mod foo;");
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo");
        assert!(
            imp.is_side_effect,
            "mod declarations must have is_side_effect = true"
        );
        assert!(!imp.is_type_only);

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "ModDeclaration");
    }

    /// `mod bar;` produces one ImportRecord with specifier "bar" and
    /// rust.kind["bar"] = "ModDeclaration".
    #[test]
    fn mod_declaration_different_name() {
        let source = "mod bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "bar");

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["bar"], "ModDeclaration");
    }

    /// Multiple `mod` declarations each produce their own ImportRecord.
    #[test]
    fn multiple_mod_declarations() {
        let source = "mod foo;\nmod bar;\nmod baz;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 3);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"foo"));
        assert!(specs.contains(&"bar"));
        assert!(specs.contains(&"baz"));

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "ModDeclaration");
        assert_eq!(kinds["bar"], "ModDeclaration");
        assert_eq!(kinds["baz"], "ModDeclaration");
    }

    /// All mod declarations have is_side_effect = true.
    #[test]
    fn mod_declaration_is_side_effect_true() {
        let source = "mod foo;\nmod bar;";
        let (parsed, _, _) = parse_rust(source);
        for imp in &parsed.imports {
            assert!(
                imp.is_side_effect,
                "all mod declarations must be side-effect imports"
            );
        }
    }

    // -----------------------------------------------------------------------
    // mod foo { ... } — inline modules are NOT extracted
    // -----------------------------------------------------------------------

    /// Inline `mod foo { ... }` does NOT produce an ImportRecord.
    #[test]
    fn inline_mod_is_not_extracted() {
        let source = "mod foo { pub fn bar() {} }";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            0,
            "inline mod blocks must not produce imports"
        );
    }

    /// Inline mod with nested declarations is also skipped.
    #[test]
    fn inline_mod_with_use_inside_is_not_extracted() {
        // The use inside the inline mod is at a deeper scope, not top-level.
        // The parser only walks top-level children, so this should produce 0 imports.
        let source = "mod inner { use std::fmt::Write; }";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            0,
            "use declarations inside inline mods must not be extracted"
        );
    }

    /// File with both inline and file-based mod declarations: only file-based mod is extracted.
    #[test]
    fn mixed_inline_and_file_mod() {
        let source = "mod inline_mod { fn foo() {} }\nmod file_mod;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "file_mod");
    }

    // -----------------------------------------------------------------------
    // extern crate declarations
    // -----------------------------------------------------------------------

    /// `extern crate log;` produces one ImportRecord with specifier "log",
    /// rust.kind["log"] = "ExternCrateDecl", no namespace/names.
    #[test]
    fn extern_crate_simple() {
        let source = "extern crate log;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "log");
        assert!(
            imp.namespace.is_none(),
            "extern crate without alias has no namespace"
        );
        assert!(imp.names.is_empty());
        assert!(!imp.is_side_effect);
        assert!(!imp.is_type_only);

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["log"], "ExternCrateDecl");
    }

    /// `extern crate foo as bar;` produces one ImportRecord with specifier "foo",
    /// rust.kind["foo"] = "ExternCrateDecl", and namespace = Some("bar").
    #[test]
    fn extern_crate_with_alias() {
        let source = "extern crate foo as bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo");
        assert_eq!(
            imp.namespace
                .expect("alias stored in namespace")
                .resolve(&interner),
            "bar"
        );

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["foo"], "ExternCrateDecl");
    }

    /// Multiple extern crate declarations each produce their own ImportRecord.
    #[test]
    fn multiple_extern_crates() {
        let source = "extern crate serde;\nextern crate log;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 2);

        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(specs.contains(&"serde"));
        assert!(specs.contains(&"log"));

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["serde"], "ExternCrateDecl");
        assert_eq!(kinds["log"], "ExternCrateDecl");
    }

    // -----------------------------------------------------------------------
    // pub use — re-exports create ExportRecords in addition to ImportRecords
    // -----------------------------------------------------------------------

    /// `pub use foo::Bar;` produces one ImportRecord AND one ExportRecord.
    /// ExportRecord: kind = ReExportNamed { source: "foo::Bar" }, names empty.
    #[test]
    fn pub_use_named_produces_import_and_export() {
        let source = "pub use foo::Bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            1,
            "pub use must produce an ImportRecord"
        );
        assert_eq!(
            parsed.exports.len(),
            1,
            "pub use must produce an ExportRecord"
        );

        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo::Bar");

        let exp = &parsed.exports[0];
        use soll_parser::types::ExportKind;
        match &exp.kind {
            ExportKind::ReExportNamed { source } => {
                assert_eq!(source.resolve(&interner), "foo::Bar");
            }
            other => panic!("expected ReExportNamed, got {:?}", other),
        }
        assert!(exp.names.is_empty());
        assert!(!exp.is_type_only);
    }

    /// `pub use foo::*;` produces one ImportRecord AND one ExportRecord.
    /// ExportRecord: kind = ReExportWildcard { source: "foo::*" }.
    #[test]
    fn pub_use_wildcard_produces_import_and_export() {
        let source = "pub use foo::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            1,
            "pub use wildcard must produce an ImportRecord"
        );
        assert_eq!(
            parsed.exports.len(),
            1,
            "pub use wildcard must produce an ExportRecord"
        );

        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo::*");
        assert_eq!(imp.namespace.unwrap().resolve(&interner), "*");

        let exp = &parsed.exports[0];
        use soll_parser::types::ExportKind;
        match &exp.kind {
            ExportKind::ReExportWildcard { source } => {
                assert_eq!(source.resolve(&interner), "foo::*");
            }
            other => panic!("expected ReExportWildcard, got {:?}", other),
        }
    }

    /// `pub use crate::foo::Bar;` produces an ExportRecord with ReExportNamed { source: "foo::Bar" }.
    /// The specifier has "crate::" prefix stripped per existing convention.
    #[test]
    fn pub_use_crate_relative_named() {
        let source = "pub use crate::foo::Bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.exports.len(), 1);

        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "foo::Bar");

        let exp = &parsed.exports[0];
        use soll_parser::types::ExportKind;
        match &exp.kind {
            ExportKind::ReExportNamed { source } => {
                assert_eq!(source.resolve(&interner), "foo::Bar");
            }
            other => panic!("expected ReExportNamed, got {:?}", other),
        }
    }

    /// `pub use crate::*;` produces an ExportRecord with ReExportWildcard { source: "" }.
    #[test]
    fn pub_use_crate_wildcard() {
        let source = "pub use crate::*;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.exports.len(), 1);

        let exp = &parsed.exports[0];
        use soll_parser::types::ExportKind;
        match &exp.kind {
            ExportKind::ReExportWildcard { source } => {
                // "crate::" prefix is stripped, leaving empty specifier
                assert_eq!(source.resolve(&interner), "");
            }
            other => panic!("expected ReExportWildcard, got {:?}", other),
        }
    }

    /// `pub use foo::{Bar, Baz};` produces two ImportRecords and two ExportRecords.
    #[test]
    fn pub_use_list_produces_multiple_exports() {
        let source = "pub use foo::{Bar, Baz};";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            2,
            "pub use list must produce two ImportRecords"
        );
        assert_eq!(
            parsed.exports.len(),
            2,
            "pub use list must produce two ExportRecords"
        );

        let import_specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(import_specs.contains(&"foo::Bar"));
        assert!(import_specs.contains(&"foo::Baz"));

        use soll_parser::types::ExportKind;
        let export_sources: Vec<&str> = parsed
            .exports
            .iter()
            .filter_map(|e| match &e.kind {
                ExportKind::ReExportNamed { source } => Some(source.resolve(&interner)),
                _ => None,
            })
            .collect();
        assert!(export_sources.contains(&"foo::Bar"));
        assert!(export_sources.contains(&"foo::Baz"));
    }

    /// Plain (non-pub) `use foo::Bar;` does NOT produce an ExportRecord.
    #[test]
    fn non_pub_use_does_not_produce_export() {
        let source = "use foo::Bar;";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.exports.len(),
            0,
            "non-pub use must not produce exports"
        );
    }

    // -----------------------------------------------------------------------
    // pub mod — produces ImportRecord (ModDeclaration) AND ExportRecord (Named)
    // -----------------------------------------------------------------------

    /// `pub mod bar;` produces one ImportRecord and one ExportRecord.
    /// ImportRecord: specifier "bar", kind "ModDeclaration", is_side_effect true.
    /// ExportRecord: kind Named, names = [{ local: "bar", exported: "bar" }].
    #[test]
    fn pub_mod_produces_import_and_export() {
        let source = "pub mod bar;";
        let (parsed, interner, _) = parse_rust(source);
        assert_eq!(
            parsed.imports.len(),
            1,
            "pub mod must produce an ImportRecord"
        );
        assert_eq!(
            parsed.exports.len(),
            1,
            "pub mod must produce an ExportRecord"
        );

        let imp = &parsed.imports[0];
        assert_eq!(imp.specifier.resolve(&interner), "bar");
        assert!(imp.is_side_effect);

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["bar"], "ModDeclaration");

        let exp = &parsed.exports[0];
        use soll_parser::types::ExportKind;
        assert!(
            matches!(exp.kind, ExportKind::Named),
            "pub mod export must be Named kind"
        );
        assert_eq!(exp.names.len(), 1);
        assert_eq!(exp.names[0].local.resolve(&interner), "bar");
        assert_eq!(exp.names[0].exported.resolve(&interner), "bar");
        assert!(!exp.is_type_only);
    }

    /// Private `mod bar;` (no pub) does NOT produce an ExportRecord.
    #[test]
    fn private_mod_does_not_produce_export() {
        let source = "mod bar;";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.exports.len(),
            0,
            "private mod must not produce exports"
        );
    }

    // -----------------------------------------------------------------------
    // Span preservation
    // -----------------------------------------------------------------------

    /// mod declaration ImportRecord has a non-zero span.
    #[test]
    fn mod_declaration_has_span() {
        let source = "mod foo;";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert!(
            parsed.imports[0].span.end > parsed.imports[0].span.start,
            "span must be non-empty"
        );
    }

    /// extern crate ImportRecord has a non-zero span.
    #[test]
    fn extern_crate_has_span() {
        let source = "extern crate log;";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.imports.len(), 1);
        assert!(
            parsed.imports[0].span.end > parsed.imports[0].span.start,
            "span must be non-empty"
        );
    }

    /// pub use ExportRecord has a non-zero span.
    #[test]
    fn pub_use_export_has_span() {
        let source = "pub use foo::Bar;";
        let (parsed, _, _) = parse_rust(source);
        assert_eq!(parsed.exports.len(), 1);
        assert!(
            parsed.exports[0].span.end > parsed.exports[0].span.start,
            "export span must be non-empty"
        );
    }

    // -----------------------------------------------------------------------
    // Mixed declarations — all constructs together
    // -----------------------------------------------------------------------

    /// A file with all supported constructs at once produces correct totals.
    #[test]
    fn all_constructs_together() {
        let source = r#"
mod submodule;
mod inline { fn x() {} }
extern crate log;
extern crate serde as s;
use std::collections::HashMap;
pub use crate::types::Foo;
pub mod bar;
"#;
        let (parsed, interner, _) = parse_rust(source);

        // Imports: submodule (mod), log (extern crate), serde (extern crate),
        //          std::collections::HashMap (use), types::Foo (pub use), bar (pub mod)
        assert_eq!(parsed.imports.len(), 6, "expected 6 imports");

        let import_specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect();
        assert!(import_specs.contains(&"submodule"));
        assert!(import_specs.contains(&"log"));
        assert!(import_specs.contains(&"serde"));
        assert!(import_specs.contains(&"std::collections::HashMap"));
        assert!(import_specs.contains(&"types::Foo"));
        assert!(import_specs.contains(&"bar"));

        // Exports: types::Foo (pub use) and bar (pub mod)
        assert_eq!(parsed.exports.len(), 2, "expected 2 exports");

        let kinds: HashMap<String, String> = parsed.annotations.get(&RUST_KIND).unwrap();
        assert_eq!(kinds["submodule"], "ModDeclaration");
        assert_eq!(kinds["log"], "ExternCrateDecl");
        assert_eq!(kinds["serde"], "ExternCrateDecl");
        assert_eq!(kinds["bar"], "ModDeclaration");
    }

    #[test]
    fn file_module_in_inline_path_module_has_the_path_in_its_specifier() {
        let source =
            "#[path = \"custom\"]\nmod inline {\n    mod leaf;\n}\nmod plain {\n    mod other;\n}";
        let (parsed, interner, _) = parse_rust(source);
        let specs: Vec<&str> = parsed
            .imports
            .iter()
            .map(|imp| imp.specifier.resolve(&interner))
            .collect();
        assert_eq!(specs, vec!["mod inline@custom::leaf", "mod plain::other"]);
    }
}
