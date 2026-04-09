//! Tests for the LanguageParser trait and TypeScriptParser implementation.
//!
//! These tests verify that:
//! 1. The LanguageParser trait exists with the correct signature
//! 2. TypeScriptParser implements LanguageParser
//! 3. TypeScriptParser produces the same results as the existing parse_typescript function
//! 4. TypeScriptParser correctly derives is_tsx/is_dts from file extension

use filescope_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use filescope_parser::parse_typescript;
use filescope_parser::traits::{LanguageParser, TypeScriptParser};

mod language_parser_trait {
    use super::*;

    // --- Trait object safety ---

    #[test]
    fn language_parser_is_object_safe() {
        // Verify the trait can be used as a trait object
        let parser: Box<dyn LanguageParser> = Box::new(TypeScriptParser);
        assert!(!parser.languages().is_empty());
    }

    // --- TypeScriptParser::languages ---

    #[test]
    fn typescript_parser_handles_ts_languages() {
        let parser = TypeScriptParser;
        let langs = parser.languages();
        assert!(langs.contains(&Language::TypeScript));
        assert!(langs.contains(&Language::TypeScriptReact));
        assert!(langs.contains(&Language::JavaScript));
        assert!(langs.contains(&Language::JavaScriptReact));
    }

    #[test]
    fn typescript_parser_does_not_handle_rust() {
        let parser = TypeScriptParser;
        assert!(!parser.languages().contains(&Language::Rust));
    }

    #[test]
    fn typescript_parser_does_not_handle_kotlin() {
        let parser = TypeScriptParser;
        assert!(!parser.languages().contains(&Language::Kotlin));
    }

    // --- TypeScriptParser::parse for .ts files ---

    #[test]
    fn parse_ts_file_extracts_imports() {
        let parser = TypeScriptParser;
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/main.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let parsed = parser.parse(
            "import { foo } from './bar';",
            &path,
            file_id,
            &mut interner,
            &mut diagnostics,
        );

        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./bar");
    }

    #[test]
    fn parse_tsx_file_handles_jsx() {
        let parser = TypeScriptParser;
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/App.tsx".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let parsed = parser.parse(
            "import React from 'react';\nconst App = () => <div>Hello</div>;\nexport default App;",
            &path,
            file_id,
            &mut interner,
            &mut diagnostics,
        );

        assert_eq!(parsed.imports.len(), 1);
        assert!(diagnostics.is_empty(), "TSX should parse without errors");
    }

    #[test]
    fn parse_dts_file_detected_from_extension() {
        let parser = TypeScriptParser;
        let mut interner = Interner::new();
        let mut diagnostics = DiagnosticBag::new();
        let path = RootRelativePath::new("src/types.d.ts".to_string());
        let file_id = FileId::from_root_relative(&path, &mut interner);

        let parsed = parser.parse(
            "export declare function foo(): void;",
            &path,
            file_id,
            &mut interner,
            &mut diagnostics,
        );

        // d.ts files should parse without errors. The lightweight parser
        // does not track local declarations (only re-exports with source
        // specifiers), so exports.len() == 0 is expected for this input.
        assert!(diagnostics.is_empty());
        assert_eq!(parsed.exports.len(), 0);
    }

    // --- Equivalence with parse_typescript ---

    #[test]
    fn trait_parse_matches_direct_parse_for_ts() {
        let source = "import { a } from './mod';\nexport const b = 1;";
        let parser = TypeScriptParser;

        // Via trait
        let mut interner1 = Interner::new();
        let mut diag1 = DiagnosticBag::new();
        let path = RootRelativePath::new("src/file.ts".to_string());
        let file_id1 = FileId::from_root_relative(&path, &mut interner1);
        let parsed1 = parser.parse(source, &path, file_id1, &mut interner1, &mut diag1);

        // Via direct function
        let mut interner2 = Interner::new();
        let mut diag2 = DiagnosticBag::new();
        let file_id2 = FileId::new(interner2.intern("src/file.ts"));
        let parsed2 = parse_typescript(source, file_id2, false, false, &mut interner2, &mut diag2);

        assert_eq!(parsed1.imports.len(), parsed2.imports.len());
        assert_eq!(parsed1.exports.len(), parsed2.exports.len());
        assert_eq!(parsed1.dynamic_imports.len(), parsed2.dynamic_imports.len());
    }

    // --- Debug trait ---

    #[test]
    fn typescript_parser_implements_debug() {
        let parser = TypeScriptParser;
        let debug_str = format!("{:?}", parser);
        assert!(debug_str.contains("TypeScriptParser"));
    }

    // --- Send + Sync ---

    #[test]
    fn typescript_parser_is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TypeScriptParser>();
    }
}
