//! Rust source file parser using tree-sitter-rust.
//!
//! `RustParser` implements [`LanguageParser`] for `.rs` files. It uses the
//! tree-sitter Rust grammar to extract `use` declarations from each file,
//! producing a [`ParsedFile`] that feeds into the graph-construction pipeline.
//!
//! Each `use` declaration is represented as an [`ImportRecord`] whose specifier
//! is the path after any leading `crate::`, `super::`, or `self::` prefix. The
//! kind of the leading prefix is stored in the `"rust.kind"` annotation as a
//! `HashMap<String, String>` mapping specifier string → kind string.
//!
//! Nested use trees (`use std::{a, b}`) are recursively flattened into
//! individual `ImportRecord` entries. Wildcards (`use foo::*`) produce a single
//! record with `namespace = Some("*")`.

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
/// - All `use` declarations (including nested use trees and wildcards) as
///   [`ImportRecord`] entries. Nested trees are recursively flattened — for
///   example `use std::{collections::HashMap, io::Write}` yields two records.
///   The specifier is the full use path with any leading `crate::`, `super::`,
///   or `self::` prefix stripped.
/// - A `"rust.kind"` annotation (`HashMap<String, String>`) that maps each
///   specifier string to its kind (`"CrateRelative"`, `"SuperRelative"`,
///   `"SelfRelative"`, `"ExternCrate"`).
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

    /// Parses Rust source and returns use declarations as imports.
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
                let span = Span {
                    start: child.start_byte() as u32,
                    end: child.end_byte() as u32,
                };
                if let Some(argument) = child.child_by_field_name("argument") {
                    extract_use_tree(
                        &argument,
                        source_bytes,
                        span,
                        "",
                        interner,
                        &mut rust_kinds,
                        &mut imports,
                    );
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

/// Recursively walks a use tree node and appends `ImportRecord` entries to
/// `out`.
///
/// `prefix` is the accumulated path from parent `scoped_use_list` nodes. Each
/// leaf of the use tree produces exactly one `ImportRecord`. The kind is
/// determined from the leftmost token in the entire path (including `prefix`).
///
/// Tree shapes handled:
/// - `identifier` — bare leaf (e.g. `HashMap`, `config`)
/// - `scoped_identifier` — multi-segment path (e.g. `utils::helper`)
/// - `use_as_clause` — aliased leaf (e.g. `HashMap as HM`)
/// - `scoped_use_list` — `<path>::{…}` — recurse with accumulated prefix
/// - `use_list` — `{…}` — recurse each item with the current prefix
/// - `use_wildcard` — `<path>::*` or bare `*` — emit a wildcard record
/// - `self` — the `self` keyword inside a use list — emit the parent path as
///   the specifier (leaf = parent path itself)
/// - `crate` / `super` — bare keyword prefixes with no path after them; skip
fn extract_use_tree(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    span: Span,
    prefix: &str,
    interner: &mut Interner,
    rust_kinds: &mut HashMap<String, String>,
    out: &mut Vec<ImportRecord>,
) {
    match node.kind() {
        "scoped_use_list" => {
            // `<path>::{<list>}` — extract the path prefix and recurse into the list.
            //
            // The `path` field holds the LHS path (e.g. `std::collections` or
            // `super`). The `list` field holds the `use_list` node.
            let path_node = match node.child_by_field_name("path") {
                Some(n) => n,
                None => return,
            };
            let list_node = match node.child_by_field_name("list") {
                Some(n) => n,
                None => return,
            };

            // Build the new accumulated prefix by concatenating the parent
            // prefix with the text of the path node.
            let path_text = match path_node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return,
            };
            let new_prefix = build_prefix(prefix, path_text);

            // Recurse into the use_list's direct children.
            extract_use_tree(
                &list_node,
                source,
                span,
                &new_prefix,
                interner,
                rust_kinds,
                out,
            );
        }

        "use_list" => {
            // `{<item>, <item>, …}` — iterate the named children (skipping
            // punctuation tokens like `{`, `}`, `,`).
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                match child.kind() {
                    // Skip structural punctuation.
                    "{" | "}" | "," => continue,
                    _ => extract_use_tree(&child, source, span, prefix, interner, rust_kinds, out),
                }
            }
        }

        "use_wildcard" => {
            // `<path>::*` — the prefix before `*` becomes the specifier.
            //
            // The path can be a `scoped_identifier`, an `identifier`, `crate`,
            // `super`, or `self`. Everything up to (but not including) the `*`
            // child is the path.
            let wildcard_path = build_wildcard_path(node, source);
            let full_path = build_prefix(prefix, &wildcard_path);
            let (kind, specifier_str) = classify_and_strip(&full_path);

            rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            let star = SymbolId::new(interner.intern("*"));
            out.push(ImportRecord {
                specifier,
                names: vec![],
                default: None,
                namespace: Some(star),
                is_type_only: false,
                is_side_effect: false,
                span,
            });
        }

        "self" => {
            // `use foo::{self, …}` — `self` is the module itself; emit the
            // parent prefix as the specifier (stripping the leading keyword).
            if prefix.is_empty() {
                return;
            }
            let (kind, specifier_str) = classify_and_strip(prefix);
            rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            });
        }

        "identifier" => {
            // Simple bare name leaf (e.g. `HashMap`, `config`).
            let name = match node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return,
            };
            let full_path = build_prefix(prefix, name);
            let (kind, specifier_str) = classify_and_strip(&full_path);
            rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            });
        }

        "scoped_identifier" => {
            // Multi-segment path leaf (e.g. `utils::helper`, `collections::HashMap`).
            let path_text = match node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return,
            };
            let full_path = build_prefix(prefix, path_text);
            let (kind, specifier_str) = classify_and_strip(&full_path);
            rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            out.push(ImportRecord {
                specifier,
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            });
        }

        "use_as_clause" => {
            // `<path> as <alias>` — the path is either an `identifier` or a
            // `scoped_identifier`. The alias becomes the local binding name and
            // the last segment of the path becomes the imported name.
            let path_node = match node.child_by_field_name("path") {
                Some(n) => n,
                None => return,
            };
            let alias_node = match node.child_by_field_name("alias") {
                Some(n) => n,
                None => return,
            };
            let alias_text = match alias_node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return,
            };
            let path_text = match path_node.utf8_text(source) {
                Ok(t) => t,
                Err(_) => return,
            };

            // The last segment of the path is the imported symbol name.
            let imported_name = last_segment(path_text);

            let full_path = build_prefix(prefix, path_text);
            let (kind, specifier_str) = classify_and_strip(&full_path);

            rust_kinds.insert(specifier_str.to_owned(), kind.as_str().to_owned());
            let specifier = ModuleSpecifier::new(interner.intern(specifier_str));
            let local = SymbolId::new(interner.intern(alias_text));
            let imported = SymbolId::new(interner.intern(imported_name));
            out.push(ImportRecord {
                specifier,
                names: vec![ImportedName { local, imported }],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span,
            });
        }

        // Bare keyword nodes that appear directly as the use_declaration's
        // argument (e.g. `use crate;`, `use super;`, `use self;`) — unusual
        // in practice; skip.
        "crate" | "super" => {}

        // Unknown or unsupported node kinds — skip silently.
        _ => {}
    }
}

/// Collects the path text from a `use_wildcard` node, excluding the `*` child.
///
/// A `use_wildcard` node looks like `<path>::*`. The path child can be a
/// `scoped_identifier`, an `identifier`, `crate`, `super`, or `self`. This
/// function returns the text of that path child. If there is no path child (a
/// bare `*`, which is not valid Rust but which tree-sitter may produce on error
/// recovery), it returns an empty string.
fn build_wildcard_path(node: &tree_sitter::Node<'_>, source: &[u8]) -> String {
    // Walk children and collect everything that is not `::` or `*`.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "::" | "*" => continue,
            _ => {
                if let Ok(text) = child.utf8_text(source) {
                    return text.to_owned();
                }
            }
        }
    }
    String::new()
}

/// Combines an accumulated `prefix` with a new `segment`, joining with `::`.
///
/// Returns the segment unchanged when the prefix is empty, avoiding a spurious
/// leading `::`.
fn build_prefix(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else {
        format!("{}::{}", prefix, segment)
    }
}

/// Classifies the [`RustKind`] of a full path string and strips its leading
/// keyword prefix, returning `(kind, specifier_str)`.
///
/// Examples:
/// - `"crate::foo::Bar"` → `(CrateRelative, "foo::Bar")`
/// - `"super::util"` → `(SuperRelative, "util")`
/// - `"self::helper"` → `(SelfRelative, "helper")`
/// - `"serde::Serialize"` → `(ExternCrate, "serde::Serialize")`
/// - `"crate"` → `(CrateRelative, "")` — bare `crate` keyword
/// - `"super"` → `(SuperRelative, "")` — bare `super` keyword
fn classify_and_strip(full_path: &str) -> (RustKind, &str) {
    if let Some(rest) = full_path.strip_prefix("crate::") {
        (RustKind::CrateRelative, rest)
    } else if full_path == "crate" {
        (RustKind::CrateRelative, "")
    } else if let Some(rest) = full_path.strip_prefix("super::") {
        (RustKind::SuperRelative, rest)
    } else if full_path == "super" {
        (RustKind::SuperRelative, "")
    } else if let Some(rest) = full_path.strip_prefix("self::") {
        (RustKind::SelfRelative, rest)
    } else if full_path == "self" {
        (RustKind::SelfRelative, "")
    } else {
        (RustKind::ExternCrate, full_path)
    }
}

/// Returns the last `::`-delimited segment of a path string.
///
/// For example:
/// - `"collections::HashMap"` → `"HashMap"`
/// - `"HashMap"` → `"HashMap"`
///
/// Used when building `ImportedName.imported` for aliased imports inside use
/// lists — the imported symbol is always the last named segment of the path.
fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}
