//! Kotlin source file parser using tree-sitter-kotlin-ng.
//!
//! `KotlinParser` implements [`LanguageParser`] for `.kt` and `.kts` files. It
//! uses the tree-sitter Kotlin grammar to extract import statements and the
//! package declaration from each file, producing a [`ParsedFile`] that feeds
//! into the graph-construction pipeline.
//!
//! Kotlin has no explicit export syntax — every `public` (default) declaration
//! is implicitly exported. `KotlinParser` therefore produces an empty
//! `exports` vec and an empty `dynamic_imports` vec. The import specifiers use
//! the fully-qualified Java/Kotlin class name (e.g. `com.example.UserService`)
//! so the resolver can map them to file paths via the package-to-directory
//! convention.

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::Language;
use soll_core::path::RootRelativePath;
use soll_core::{Annotations, DiagnosticBag, FileId, Interner, ModuleSpecifier, Span};

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ParsedFile};

/// The languages handled by `KotlinParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation.
static KOTLIN_LANGUAGES: &[Language] = &[Language::Kotlin];

/// Typed annotation key for the Kotlin package declaration.
///
/// The value is a `String` containing the declared package name
/// (e.g. `"com.example.service"`). Only set when the file contains a
/// `package` declaration.
/// Typed annotation key for the Kotlin package declaration.
///
/// The value is a `String` containing the declared package name
/// (e.g. `"com.example.service"`). Only set when the file contains a
/// `package` declaration. Exported so the resolver can read this key
/// from file-fact annotations.
pub const KOTLIN_PACKAGE: AnnotationKey<String> =
    AnnotationKey::new("kotlin.package", TypeTag::String);

/// The built-in Kotlin parser.
///
/// Uses tree-sitter-kotlin-ng to parse `.kt` and `.kts` source files. For each
/// file it extracts:
/// - All `import` statements as [`ImportRecord`] entries. The specifier is the
///   fully-qualified name (e.g. `"com.example.service.UserService"`). Wildcard
///   imports (`import X.*`) include the `.*` suffix. Aliased imports
///   (`import X as Y`) use the original name `X` as the specifier.
/// - The `package` declaration, stored in the `annotations` bag under the key
///   `"kotlin.package"`.
///
/// Kotlin has no explicit export syntax (all public declarations are implicitly
/// exported), so `exports` is always empty. Kotlin also has no dynamic
/// `import()` expression, so `dynamic_imports` is always empty.
#[derive(Debug)]
pub struct KotlinParser;

impl LanguageParser for KotlinParser {
    fn languages(&self) -> &[Language] {
        KOTLIN_LANGUAGES
    }

    /// Parses Kotlin source and returns imports and package annotation.
    ///
    /// Parse errors are silently dropped — tree-sitter always returns a
    /// best-effort tree, even for malformed input — so `diagnostics` is
    /// currently unused but kept for API consistency with other parsers.
    fn parse(
        &self,
        source: &str,
        _path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let source_bytes = source.as_bytes();

        let mut ts_parser = tree_sitter::Parser::new();
        ts_parser
            .set_language(&tree_sitter_kotlin_ng::LANGUAGE.into())
            .expect("tree-sitter-kotlin-ng grammar must load successfully");

        // tree-sitter always returns a tree — even on parse errors it produces
        // a best-effort result with ERROR nodes embedded. We proceed with that
        // best-effort tree rather than failing.
        let tree = ts_parser
            .parse(source_bytes, None)
            .expect("tree-sitter::Parser::parse must return a tree for non-empty grammars");

        let root = tree.root_node();

        let mut imports = Vec::new();
        let mut annotations = Annotations::new();

        // Walk the top-level children of the file node. Kotlin source files
        // have an optional package_header, followed by zero or more import
        // nodes, followed by declarations. We only need the first two kinds.
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            let kind = child.kind();
            match kind {
                "package_header" => {
                    // package_header contains exactly one qualified_identifier child.
                    // Extract its source text as the package name.
                    if let Some(pkg) = extract_package_name(&child, source_bytes) {
                        annotations.set(&KOTLIN_PACKAGE, &pkg);
                    }
                }
                "import" => {
                    if let Some(record) = extract_import(&child, source_bytes, interner) {
                        imports.push(record);
                    }
                }
                _ => {
                    // Declarations, comments, and other top-level nodes are
                    // not relevant for import graph construction.
                }
            }
        }

        ParsedFile {
            file_id,
            imports,
            exports: vec![],
            annotations,
        }
    }
}

/// Extracts the package name string from a `package_header` tree-sitter node.
///
/// Returns `None` if the node has no `qualified_identifier` child (which would
/// indicate a malformed tree; normal Kotlin always includes the package path).
fn extract_package_name(node: &tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    // package_header ::= 'package' qualified_identifier ';'?
    // The qualified_identifier is the only named child.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "qualified_identifier" {
            return child.utf8_text(source).ok().map(str::to_owned);
        }
    }
    None
}

/// Extracts a single import declaration from an `import` tree-sitter node.
///
/// Returns `None` only when the node contains no `qualified_identifier` child
/// (malformed tree). For wildcard imports the `.*` suffix is appended to the
/// specifier. For aliased imports only the original name is used.
fn extract_import(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    interner: &mut Interner,
) -> Option<ImportRecord> {
    // import ::= 'import' qualified_identifier ('.' '*' | 'as' identifier)? ';'?
    //
    // Strategy: find the qualified_identifier named child to get the base
    // specifier, then check whether the raw node text contains `.*` (wildcard)
    // or `as ` (alias). Using the raw text for the suffix is simpler than
    // walking unnamed token children.

    let mut qualified_text: Option<&str> = None;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "qualified_identifier" {
            qualified_text = child.utf8_text(source).ok();
            break;
        }
    }

    let base = qualified_text?;

    // Detect wildcard: the import node's full source text ends with `.*`
    // (possibly followed by optional whitespace and `;`).
    let node_text = node.utf8_text(source).unwrap_or("");

    // Build the specifier: for wildcards append `.*`; for aliased or plain
    // imports use only the base qualified name.
    let specifier_str: String = if is_wildcard_import(node_text, base) {
        format!("{}.*", base)
    } else {
        base.to_owned()
    };

    let span = Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    };

    let specifier = ModuleSpecifier::new(interner.intern(&specifier_str));

    Some(ImportRecord {
        all_specifiers_type: false,
        specifier,
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: false,
        span,
    })
}

/// Returns `true` when the import is a wildcard import (`import X.*`).
///
/// We check whether the raw import node text contains `.*` after the base
/// qualified identifier. This is more reliable than inspecting unnamed token
/// children in the tree-sitter CST.
fn is_wildcard_import(node_text: &str, base: &str) -> bool {
    // After the base identifier, the rest of the token stream must contain `.*`.
    // Example: "import com.example.util.*" → after "com.example.util" we see ".*"
    let after_base = node_text
        .find(base)
        .map(|idx| &node_text[idx + base.len()..]);
    after_base.map(|rest| rest.contains(".*")).unwrap_or(false)
}
