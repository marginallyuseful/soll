//! Tests for KotlinParser — tree-sitter-kotlin based import extraction.
//!
//! These tests define the correctness contract for Kotlin source file parsing.
//! KotlinParser extracts import statements and package declarations from .kt files.

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, Language, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::KotlinParser;

/// Local typed key matching the parser's private `KOTLIN_PACKAGE` constant.
const KOTLIN_PACKAGE: AnnotationKey<String> = AnnotationKey::new("kotlin.package", TypeTag::String);

fn parse_kotlin(source: &str) -> (soll_parser::ParsedFile, Interner, DiagnosticBag) {
    let parser = KotlinParser;
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new("src/main/kotlin/com/example/Test.kt".to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner, diagnostics)
}

mod kotlin_parser {
    use super::*;

    // --- LanguageParser trait compliance ---

    #[test]
    fn handles_kotlin_language() {
        let parser = KotlinParser;
        assert_eq!(parser.languages(), &[Language::Kotlin]);
    }

    #[test]
    fn does_not_handle_typescript() {
        let parser = KotlinParser;
        assert!(!parser.languages().contains(&Language::TypeScript));
    }

    #[test]
    fn implements_debug() {
        let parser = KotlinParser;
        let debug = format!("{:?}", parser);
        assert!(debug.contains("KotlinParser"));
    }

    #[test]
    fn is_send_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<KotlinParser>();
    }

    // --- Simple imports ---

    #[test]
    fn single_import() {
        let (parsed, interner, _) =
            parse_kotlin("package com.example\n\nimport com.example.service.UserService\n");
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "com.example.service.UserService"
        );
    }

    #[test]
    fn multiple_imports() {
        let source = r#"
package com.example

import com.example.service.UserService
import com.example.repository.UserRepository
import org.springframework.web.bind.annotation.RestController
"#;
        let (parsed, interner, _) = parse_kotlin(source);
        assert_eq!(parsed.imports.len(), 3);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "com.example.service.UserService"
        );
        assert_eq!(
            parsed.imports[1].specifier.resolve(&interner),
            "com.example.repository.UserRepository"
        );
        assert_eq!(
            parsed.imports[2].specifier.resolve(&interner),
            "org.springframework.web.bind.annotation.RestController"
        );
    }

    // --- Wildcard imports ---

    #[test]
    fn wildcard_import() {
        let (parsed, interner, _) =
            parse_kotlin("package com.example\n\nimport com.example.util.*\n");
        assert_eq!(parsed.imports.len(), 1);
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "com.example.util.*"
        );
    }

    // --- Import with alias ---

    #[test]
    fn aliased_import() {
        let source = "package com.example\n\nimport com.example.model.User as AppUser\n";
        let (parsed, interner, _) = parse_kotlin(source);
        assert_eq!(parsed.imports.len(), 1);
        // The specifier should be the original fully-qualified name
        assert_eq!(
            parsed.imports[0].specifier.resolve(&interner),
            "com.example.model.User"
        );
    }

    // --- No imports ---

    #[test]
    fn file_with_no_imports() {
        let source = "package com.example\n\nclass Simple\n";
        let (parsed, _, _) = parse_kotlin(source);
        assert_eq!(parsed.imports.len(), 0);
    }

    // --- Package declaration ---

    #[test]
    fn package_declaration_in_annotations() {
        let source = "package com.example.users\n\nimport com.example.util.Logger\n";
        let (parsed, _, _) = parse_kotlin(source);
        // Package declaration should be stored in annotations
        let pkg: Option<String> = parsed.annotations.get_typed(&KOTLIN_PACKAGE);
        assert_eq!(pkg.as_deref(), Some("com.example.users"));
    }

    #[test]
    fn no_package_declaration() {
        let source = "class RootLevel\n";
        let (parsed, _, _) = parse_kotlin(source);
        let pkg: Option<String> = parsed.annotations.get_typed(&KOTLIN_PACKAGE);
        assert!(pkg.is_none());
    }

    // --- Edge cases ---

    #[test]
    fn empty_file() {
        let (parsed, _, diagnostics) = parse_kotlin("");
        assert_eq!(parsed.imports.len(), 0);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn file_with_only_comments() {
        let source = "// This is a comment\n/* Multi-line\ncomment */\n";
        let (parsed, _, diagnostics) = parse_kotlin(source);
        assert_eq!(parsed.imports.len(), 0);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn spring_controller_with_annotations() {
        let source = r#"
package com.example.controller

import org.springframework.web.bind.annotation.RestController
import org.springframework.web.bind.annotation.GetMapping
import org.springframework.web.bind.annotation.RequestMapping
import com.example.service.UserService

@RestController
@RequestMapping("/api/users")
class UserController(private val userService: UserService) {

    @GetMapping("/{id}")
    fun getUser(@PathVariable id: Long) = userService.findById(id)
}
"#;
        let (parsed, interner, diagnostics) = parse_kotlin(source);
        assert!(
            diagnostics.is_empty(),
            "Valid Kotlin should parse without errors"
        );
        assert_eq!(parsed.imports.len(), 4);
        assert_eq!(
            parsed.imports[3].specifier.resolve(&interner),
            "com.example.service.UserService"
        );
    }

    // --- Exports (Kotlin has no explicit exports) ---

    #[test]
    fn kotlin_has_no_exports() {
        let source = r#"
package com.example

class PublicClass {
    fun publicMethod() {}
}
"#;
        let (parsed, _, _) = parse_kotlin(source);
        // Kotlin doesn't have explicit export syntax — all public declarations are implicitly exported
        assert_eq!(parsed.exports.len(), 0);
    }

    // --- Dynamic imports (Kotlin doesn't have them) ---

    #[test]
    fn kotlin_has_no_dynamic_imports() {
        let source = r#"
package com.example

import com.example.service.UserService

class Main {
    fun run() {
        val cls = Class.forName("com.example.Dynamic")
    }
}
"#;
        let (parsed, _, _) = parse_kotlin(source);
        assert!(!parsed.imports.iter().any(|i| i.is_dynamic));
    }
}
