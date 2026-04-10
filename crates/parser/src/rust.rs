//! Rust source file parser using tree-sitter-rust.
//!
//! `RustParser` implements [`LanguageParser`] for `.rs` files. It uses the
//! tree-sitter Rust grammar to extract flat `use` declarations from each file,
//! producing a [`ParsedFile`] that feeds into the graph-construction pipeline.
//!
//! Each `use` declaration is represented as an [`ImportRecord`] whose specifier
//! is the path after any leading `crate::`, `super::`, or `self::` prefix. The
//! kind of the leading prefix is stored in the `"rust.kind"` annotation as a
//! `HashMap<String, String>` mapping specifier string → kind string.
//!
//! Nested use trees (`use std::{a, b}`) and wildcards (`use foo::*`) are not
//! handled here — they are deferred to RUST-003.

use std::collections::HashMap;

use filescope_core::category::Language;
use filescope_core::path::RootRelativePath;
use filescope_core::{
    Annotations, DiagnosticBag, FileId, Interner, ModuleSpecifier, Span, SymbolId,
};

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ImportedName, ParsedFile};

/// The languages handled by `RustParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// The rust.kind annotation key.
///
/// The value is a `HashMap<String, String>` mapping each specifier string to
/// a kind string. Valid kind strings are defined by [`RustKind`].
const RUST_KIND_KEY: &str = "rust.kind";

/// Classifies the leading prefix of a Rust `use` path.
///
/// Used to populate the `"rust.kind"` annotation on [`ParsedFile`] so that the
/// resolver and downstream tools can apply the correct module resolution
/// strategy for each import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RustKind {
    /// Path starts with `crate::` (e.g. `use crate::foo::Bar`).
    CrateRelative,
    /// Path starts with `super::` (e.g. `use super::util`).
    SuperRelative,
    /// Path starts with `self::` (e.g. `use self::helper`).
    SelfRelative,
    /// Path is a bare external crate reference (e.g. `use serde::Serialize`).
    ExternCrate,
}

impl RustKind {
    /// Returns the canonical string form stored in the `"rust.kind"` annotation.
    fn as_str(self) -> &'static str {
        match self {
            RustKind::CrateRelative => "CrateRelative",
            RustKind::SuperRelative => "SuperRelative",
            RustKind::SelfRelative => "SelfRelative",
            RustKind::ExternCrate => "ExternCrate",
        }
    }
}

/// The built-in Rust parser.
///
/// Uses tree-sitter-rust to parse `.rs` source files. For each file it
/// extracts:
/// - All flat `use` declarations as [`ImportRecord`] entries. The specifier is
///   the use path with any leading `crate::`, `super::`, or `self::` prefix
///   stripped (e.g. `use crate::foo::Bar` → specifier `"foo::Bar"`). Bare
///   external crate paths (e.g. `use serde::Serialize`) are stored verbatim.
/// - A `"rust.kind"` annotation (`HashMap<String, String>`) that maps each
///   specifier string to its kind (`"CrateRelative"`, `"SuperRelative"`,
///   `"SelfRelative"`, `"ExternCrate"`).
///
/// Nested use trees (`use std::{a, b}`) and wildcard imports (`use foo::*`)
/// are silently skipped — they will be handled in RUST-003.
///
/// Rust has no explicit export syntax and no dynamic `import()` expressions,
/// so `exports` and `dynamic_imports` are always empty.
#[derive(Debug)]
pub struct RustParser;

impl RustParser {
    /// Creates a new `RustParser`.
    ///
    /// The parser is stateless; creating multiple instances is cheap and safe.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustParser {
    /// Creates a default `RustParser`.
    ///
    /// Equivalent to [`RustParser::new`]; provided so the struct can be used
    /// in contexts that require `Default`.
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for RustParser {
    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    /// Parses Rust source and returns flat use declarations as imports.
    ///
    /// Parse errors are silently tolerated — tree-sitter always returns a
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
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("tree-sitter-rust grammar must load successfully");

        // tree-sitter always returns a tree — even on parse errors it produces
        // a best-effort result with ERROR nodes embedded. We proceed with that
        // best-effort tree rather than failing.
        let tree = ts_parser
            .parse(source_bytes, None)
            .expect("tree-sitter::Parser::parse must return a tree for non-empty grammars");

        let root = tree.root_node();

        let mut imports = Vec::new();
        let mut annotations = Annotations::new();
        let mut rust_kinds: HashMap<String, String> = HashMap::new();

        // Walk top-level children of the source_file node. Rust files have an
        // unordered mix of items at the top level; we only need use_declaration
        // nodes for the import graph.
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            if child.kind() == "use_declaration" {
                if let Some(record) =
                    extract_use_declaration(&child, source_bytes, interner, &mut rust_kinds)
                {
                    imports.push(record);
                }
            }
        }

        if !rust_kinds.is_empty() {
            annotations.set(RUST_KIND_KEY, &rust_kinds);
        }

        ParsedFile {
            file_id,
            imports,
            exports: vec![],
            dynamic_imports: vec![],
            annotations,
        }
    }
}

/// Extracts a single import record from a `use_declaration` tree-sitter node.
///
/// Returns `None` when the use declaration contains a nested use tree
/// (`use_list`, `scoped_use_list`) or a wildcard (`use_wildcard`) — these are
/// deferred to RUST-003. Returns `None` for any other unrecognised shape.
///
/// Populates `rust_kinds` with a mapping from the specifier string to its kind
/// string so the caller can collect all kinds into the `"rust.kind"` annotation.
fn extract_use_declaration(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    interner: &mut Interner,
    rust_kinds: &mut HashMap<String, String>,
) -> Option<ImportRecord> {
    // use_declaration has a required field named "argument" that holds the
    // actual use tree. We retrieve it via child_by_field_name.
    let argument = node.child_by_field_name("argument")?;

    let span = Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    };

    match argument.kind() {
        "use_as_clause" => {
            // `use <path> as <alias>;`
            // The `path` field is the use path and `alias` is the new local name.
            extract_use_as_clause(&argument, source, span, interner, rust_kinds)
        }
        "scoped_identifier" => {
            // `use a::b::C;` (multi-segment, no alias)
            extract_scoped_identifier(&argument, source, span, interner, rust_kinds, None)
        }
        "identifier" => {
            // `use serde;` (bare single-segment, no prefix)
            let name = argument.utf8_text(source).ok()?;
            let specifier_str = name.to_owned();
            let kind = RustKind::ExternCrate;
            rust_kinds.insert(specifier_str.clone(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(&specifier_str));
            Some(ImportRecord {
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            })
        }
        // Nested use trees and wildcards — deferred to RUST-003.
        "use_list" | "scoped_use_list" | "use_wildcard" => None,
        // `use crate;` / `use super;` / `use self;` — bare keywords with no path.
        // Unusual in practice; skip for now.
        "crate" | "super" | "self" => None,
        _ => None,
    }
}

/// Extracts a `use_as_clause` node (`use <path> as <alias>`).
///
/// The `path` child is the underlying use path (either a `scoped_identifier`
/// or a bare `identifier`). The `alias` field is the local binding name.
fn extract_use_as_clause(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    span: Span,
    interner: &mut Interner,
    rust_kinds: &mut HashMap<String, String>,
) -> Option<ImportRecord> {
    // `use_as_clause` has fields: `path` (the original path) and `alias` (the
    // new local name). The `path` field corresponds to the `argument` of an
    // ordinary use, but without its own `as` clause.
    let path_node = node.child_by_field_name("path")?;
    let alias_node = node.child_by_field_name("alias")?;
    let alias_text = alias_node.utf8_text(source).ok()?;

    match path_node.kind() {
        "scoped_identifier" => {
            // Delegate to the scoped_identifier extractor with an alias.
            extract_scoped_identifier(
                &path_node,
                source,
                span,
                interner,
                rust_kinds,
                Some(alias_text),
            )
        }
        "identifier" => {
            // `use serde as s;`
            let name = path_node.utf8_text(source).ok()?;
            let specifier_str = name.to_owned();
            let kind = RustKind::ExternCrate;
            rust_kinds.insert(specifier_str.clone(), kind.as_str().to_owned());

            let specifier = ModuleSpecifier::new(interner.intern(&specifier_str));
            let local = SymbolId::new(interner.intern(alias_text));
            let imported = SymbolId::new(interner.intern(name));
            Some(ImportRecord {
                specifier,
                names: vec![ImportedName { local, imported }],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            })
        }
        // `use crate as c;` — unusual; skip.
        _ => None,
    }
}

/// Extracts an import record from a `scoped_identifier` node.
///
/// Recursively inspects the leftmost node in the path chain to determine the
/// `RustKind`, then assembles the specifier string by stripping the leading
/// keyword prefix (`crate::`, `super::`, `self::`).
///
/// `alias` is `Some(name)` when the call originates from a `use_as_clause`.
fn extract_scoped_identifier(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    span: Span,
    interner: &mut Interner,
    rust_kinds: &mut HashMap<String, String>,
    alias: Option<&str>,
) -> Option<ImportRecord> {
    // Find the leftmost prefix to classify the kind.
    let kind = classify_scoped_identifier(node);

    // Build the full text of the scoped_identifier (e.g. "crate::foo::Bar").
    let full_text = node.utf8_text(source).ok()?;

    // Strip the leading keyword prefix to get the specifier.
    let specifier_str = strip_prefix(full_text, kind);

    rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
    let specifier = ModuleSpecifier::new(interner.intern(specifier_str));

    // For aliased imports, extract the last segment of the path as the
    // `imported` name and use the alias as `local`.
    let names = if let Some(alias_name) = alias {
        // The `name` field of the outermost scoped_identifier is the imported symbol.
        let name_node = node.child_by_field_name("name")?;
        let imported_text = name_node.utf8_text(source).ok()?;
        let local = SymbolId::new(interner.intern(alias_name));
        let imported = SymbolId::new(interner.intern(imported_text));
        vec![ImportedName { local, imported }]
    } else {
        vec![]
    };

    Some(ImportRecord {
        specifier,
        names,
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        span,
    })
}

/// Determines the [`RustKind`] of a `scoped_identifier` by walking to the
/// leftmost node in the path chain.
///
/// The leftmost node is the one whose `path` field is absent (i.e. it is the
/// root of the nested `scoped_identifier` chain). Its kind is:
/// - `"crate"` → [`RustKind::CrateRelative`]
/// - `"super"` → [`RustKind::SuperRelative`]
/// - `"self"`  → [`RustKind::SelfRelative`]
/// - `"identifier"` → [`RustKind::ExternCrate`]
fn classify_scoped_identifier(node: &tree_sitter::Node<'_>) -> RustKind {
    // Walk down the `path` chain until we reach the leftmost node that has no
    // further `path` field (i.e. its `path` field is absent or is a leaf).
    let mut current = *node;
    while let Some(path_child) = current.child_by_field_name("path") {
        current = path_child;
    }

    match current.kind() {
        "crate" => RustKind::CrateRelative,
        "super" => RustKind::SuperRelative,
        "self" => RustKind::SelfRelative,
        // Any identifier (e.g. "serde", "std") means external crate.
        _ => RustKind::ExternCrate,
    }
}

/// Strips the leading keyword prefix from a full use path text.
///
/// Given the full text of a `scoped_identifier` and the detected kind, returns
/// the portion of the path after the prefix:
/// - `"crate::foo::Bar"` with `CrateRelative` → `"foo::Bar"`
/// - `"super::util"` with `SuperRelative` → `"util"`
/// - `"self::helper"` with `SelfRelative` → `"helper"`
/// - `"serde::Serialize"` with `ExternCrate` → `"serde::Serialize"` (unchanged)
fn strip_prefix(full_text: &str, kind: RustKind) -> &str {
    let prefix = match kind {
        RustKind::CrateRelative => "crate::",
        RustKind::SuperRelative => "super::",
        RustKind::SelfRelative => "self::",
        RustKind::ExternCrate => return full_text,
    };
    full_text.strip_prefix(prefix).unwrap_or(full_text)
}
