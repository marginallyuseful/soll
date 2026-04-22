//! Tests for PHP namespace declaration and depth-0 use statement extraction.
//!
//! Verifies that `PhpParser` correctly extracts:
//! - `namespace` declarations stored as the `"php.namespace"` annotation
//! - `use` statements at brace depth 0 as `ImportRecord`s
//! - Grouped `use` with `{...}` expanded with the prefix
//! - `use function` and `use const` variants
//! - Aliases (the `as` clause is ignored — only the original specifier is recorded)

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::{LanguageParser, ParsedFile, PhpParser};

/// Local typed key matching the parser's private `PHP_NAMESPACE` constant.
const PHP_NAMESPACE: AnnotationKey<String> = AnnotationKey::new("php.namespace", TypeTag::String);

/// Helper that runs `PhpParser::parse` on a PHP source snippet.
///
/// Wraps the source in a `<?php` tag so the lexer enters PHP mode.
/// The caller provides the raw PHP body (without the opening tag).
fn parse_php(source: &str) -> (ParsedFile, Interner) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("src/Example.php"));
    let path = RootRelativePath::from_forward_slash("src/Example.php");
    let parser = PhpParser::new();
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner)
}

// ── Namespace extraction ──────────────────────────────────────────────────────

#[test]
fn namespace_simple() {
    let src = "<?php\nnamespace App\\Models;\n";
    let (parsed, _) = parse_php(src);
    let ns: String = parsed
        .annotations
        .get_typed(&PHP_NAMESPACE)
        .expect("php.namespace annotation must be present");
    assert_eq!(ns, "App\\Models");
}

#[test]
fn namespace_nested() {
    let src = "<?php\nnamespace App\\Models\\Sub;\n";
    let (parsed, _) = parse_php(src);
    let ns: String = parsed
        .annotations
        .get_typed(&PHP_NAMESPACE)
        .expect("php.namespace annotation must be present");
    assert_eq!(ns, "App\\Models\\Sub");
}

#[test]
fn namespace_global_when_absent() {
    // No namespace declaration → annotation must be set to the empty string.
    let src = "<?php\n// just a comment\n";
    let (parsed, _) = parse_php(src);
    let ns: String = parsed
        .annotations
        .get_typed(&PHP_NAMESPACE)
        .expect("php.namespace annotation must be present even when global");
    assert_eq!(ns, "");
}

// ── Plain use statements ──────────────────────────────────────────────────────

#[test]
fn use_plain() {
    let src = "<?php\nuse App\\Models\\User;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "App\\Models\\User"
    );
    assert!(parsed.imports[0].names.is_empty());
    assert!(parsed.imports[0].default.is_none());
    assert!(parsed.imports[0].namespace.is_none());
    assert!(!parsed.imports[0].is_type_only);
    assert!(!parsed.imports[0].is_side_effect);
}

#[test]
fn use_with_alias() {
    // Alias is ignored — specifier is the original FQN before `as`.
    let src = "<?php\nuse App\\Models\\User as UserModel;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "App\\Models\\User"
    );
}

#[test]
fn use_with_leading_backslash() {
    // `\App\Models\User` — leading backslash is stripped.
    let src = "<?php\nuse \\App\\Models\\User;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "App\\Models\\User"
    );
}

// ── use function / use const ──────────────────────────────────────────────────

#[test]
fn use_function() {
    let src = "<?php\nuse function App\\Helpers\\format_date;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "App\\Helpers\\format_date"
    );
}

#[test]
fn use_const() {
    let src = "<?php\nuse const App\\Config\\VERSION;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "App\\Config\\VERSION"
    );
}

// ── Grouped use statements ────────────────────────────────────────────────────

#[test]
fn use_grouped_two_items() {
    let src = "<?php\nuse App\\Services\\{Auth, Token};\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 2);
    let specs: Vec<&str> = parsed
        .imports
        .iter()
        .map(|imp| imp.specifier.resolve(&interner))
        .collect();
    assert!(specs.contains(&"App\\Services\\Auth"));
    assert!(specs.contains(&"App\\Services\\Token"));
}

#[test]
fn use_grouped_with_aliases() {
    // Aliases are ignored; both specifiers are the original FQNs.
    let src = "<?php\nuse App\\Services\\{Auth as A, Token};\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 2);
    let specs: Vec<&str> = parsed
        .imports
        .iter()
        .map(|imp| imp.specifier.resolve(&interner))
        .collect();
    assert!(specs.contains(&"App\\Services\\Auth"));
    assert!(specs.contains(&"App\\Services\\Token"));
}

#[test]
fn use_grouped_sub_namespace() {
    // Items may themselves contain backslashes.
    let src = "<?php\nuse App\\Services\\{Auth, Token\\Sub};\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 2);
    let specs: Vec<&str> = parsed
        .imports
        .iter()
        .map(|imp| imp.specifier.resolve(&interner))
        .collect();
    assert!(specs.contains(&"App\\Services\\Auth"));
    assert!(specs.contains(&"App\\Services\\Token\\Sub"));
}

// ── Multiple use statements ───────────────────────────────────────────────────

#[test]
fn multiple_use_statements() {
    let src = "<?php\nuse App\\Models\\User;\nuse App\\Models\\Post;\nuse App\\Services\\Auth;\n";
    let (parsed, interner) = parse_php(src);
    assert_eq!(parsed.imports.len(), 3);
    let specs: Vec<&str> = parsed
        .imports
        .iter()
        .map(|imp| imp.specifier.resolve(&interner))
        .collect();
    assert!(specs.contains(&"App\\Models\\User"));
    assert!(specs.contains(&"App\\Models\\Post"));
    assert!(specs.contains(&"App\\Services\\Auth"));
}

// ── Use inside comments/strings must NOT be extracted ────────────────────────

#[test]
fn use_in_line_comment_ignored() {
    let src = "<?php\n// use App\\Models\\User;\n";
    let (parsed, _) = parse_php(src);
    assert!(
        parsed.imports.is_empty(),
        "use inside line comment must not produce an ImportRecord"
    );
}

#[test]
fn use_in_block_comment_ignored() {
    let src = "<?php\n/* use App\\Models\\User; */\n";
    let (parsed, _) = parse_php(src);
    assert!(
        parsed.imports.is_empty(),
        "use inside block comment must not produce an ImportRecord"
    );
}

#[test]
fn use_in_single_quoted_string_ignored() {
    let src = "<?php\n$x = 'use App\\Models\\User;';\n";
    let (parsed, _) = parse_php(src);
    assert!(
        parsed.imports.is_empty(),
        "use inside string literal must not produce an ImportRecord"
    );
}

#[test]
fn use_in_hash_comment_ignored() {
    let src = "<?php\n# use App\\Models\\User;\n";
    let (parsed, _) = parse_php(src);
    assert!(
        parsed.imports.is_empty(),
        "use inside hash comment must not produce an ImportRecord"
    );
}

// ── Exports and dynamic imports are always empty ─────────────────────────────

#[test]
fn exports_always_empty() {
    let src = "<?php\nuse App\\Models\\User;\n";
    let (parsed, _) = parse_php(src);
    assert!(
        parsed.exports.is_empty(),
        "PHP parser must never produce export records"
    );
}

#[test]
fn dynamic_imports_always_empty() {
    let src = "<?php\nuse App\\Models\\User;\n";
    let (parsed, _) = parse_php(src);
    assert!(
        !parsed.imports.iter().any(|i| i.is_dynamic),
        "PHP parser must never produce dynamic import records"
    );
}
