//! `RustVisibilityCollector` — extracts visibility modifiers from items inside
//! inline module bodies.
//!
//! The `RustParser` (in `soll-parser`) already captures visibility
//! modifiers for top-level `use` and `mod` declarations. Items nested inside
//! inline `mod foo { ... }` blocks are not reached by the top-level walk, so
//! their `pub`, `pub(crate)`, or `pub(super)` annotations are missing from the
//! `rust.visibility` map.
//!
//! This collector fills that gap by walking into every inline `mod_item` body
//! and recording visibility information for `use_declaration` and nested
//! `mod_item` children.

use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// The languages handled by `RustVisibilityCollector`.
///
/// Only Rust files are processed; all other languages short-circuit to
/// `CollectorOutput::default()`.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Typed annotation key for nested-module visibility modifiers.
///
/// The value is a `HashMap<String, String>` mapping each specifier string
/// (the leaf name from a `use_declaration` or `mod_item` inside a nested
/// module body) to the full text of its visibility modifier (`"pub"`,
/// `"pub(crate)"`, `"pub(super)"`, etc.). Items without an explicit
/// visibility modifier are omitted.
pub const RUST_NESTED_VISIBILITY: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.nested_visibility", TypeTag::HashMapStringString);

/// Extracts visibility modifiers on items inside inline module bodies.
///
/// The core `RustParser` only walks top-level items, so visibility on items
/// inside `mod foo { ... }` blocks is invisible to it. When you have:
///
/// ```rust,ignore
/// pub mod outer {
///     pub(crate) use inner::Foo;
///     pub(super) mod helper;
/// }
/// ```
///
/// the `pub(crate)` and `pub(super)` modifiers would otherwise be lost.
/// This collector walks recursively into every inline module body and stores
/// `rust.nested_visibility[specifier] = visibility_text` so downstream tools
/// can see the full visibility picture.
///
/// Results are stored under the annotation key `"rust.nested_visibility"` as
/// a `HashMap<String, String>` so consumers can deserialise them directly.
#[derive(Debug)]
pub struct RustVisibilityCollector;

impl RustVisibilityCollector {
    /// Creates a new `RustVisibilityCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustVisibilityCollector {
    /// Returns a new `RustVisibilityCollector`.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for RustVisibilityCollector {
    fn name(&self) -> &str {
        "RustVisibility"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the Rust tree-sitter AST to collect nested-module visibility.
    ///
    /// Returns `CollectorOutput::default()` for non-Rust AST variants so the
    /// collector is safe to register in a mixed-language pipeline.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Only handle the Rust variant; skip everything else.
        let tree = match &ctx.ast {
            AstContext::Rust { tree } => tree,
            _ => return CollectorOutput::default(),
        };

        let source = ctx.source.as_bytes();
        let root = tree.root_node();

        let mut nested_visibility: HashMap<String, String> = HashMap::new();

        // Walk top-level children looking for inline mod blocks.
        let mut cursor = root.walk();
        for child in root.children(&mut cursor) {
            if child.kind() == "mod_item" {
                if let Some(body) = child.child_by_field_name("body") {
                    // This is an inline mod — walk its contents.
                    walk_mod_body(&body, source, &mut nested_visibility);
                }
            }
        }

        if nested_visibility.is_empty() {
            return CollectorOutput::default();
        }

        let mut output = CollectorOutput::default();
        output
            .annotations
            .set_typed(&RUST_NESTED_VISIBILITY, &nested_visibility);
        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Walks the direct children of a `declaration_list` (module body) node and
/// records visibility modifiers for `use_declaration` and `mod_item` children.
///
/// Recurses into nested inline `mod_item` bodies so that arbitrarily deep
/// module nesting is covered.
fn walk_mod_body(body: &tree_sitter::Node<'_>, source: &[u8], out: &mut HashMap<String, String>) {
    let mut cursor = body.walk();
    for child in body.children(&mut cursor) {
        match child.kind() {
            "use_declaration" => {
                if let Some(vis_text) = extract_visibility_text(&child, source) {
                    // Collect the leaf specifier names from this use declaration.
                    if let Some(arg) = child.child_by_field_name("argument") {
                        collect_use_leaf_names(&arg, source, &vis_text, out);
                    }
                }
            }
            "mod_item" => {
                if let Some(vis_text) = extract_visibility_text(&child, source) {
                    if let Some(name_node) = child.child_by_field_name("name") {
                        if let Ok(name) = name_node.utf8_text(source) {
                            out.insert(name.to_owned(), vis_text);
                        }
                    }
                }
                // Recurse into inline mod bodies regardless of visibility.
                if let Some(nested_body) = child.child_by_field_name("body") {
                    walk_mod_body(&nested_body, source, out);
                }
            }
            _ => {}
        }
    }
}

/// Extracts the text of the visibility modifier from a `use_declaration` or
/// `mod_item` node, if one is present.
///
/// The tree-sitter Rust grammar represents visibility as a
/// `visibility_modifier` child. Its byte range covers the full text including
/// parenthesised restrictions such as `pub(crate)` or `pub(super)`.
fn extract_visibility_text(node: &tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "visibility_modifier" {
            return child.utf8_text(source).ok().map(str::to_owned);
        }
    }
    None
}

/// Recursively collects the leaf identifier names from a `use_tree` (or any
/// argument node of a `use_declaration`) and inserts them into `out` with
/// the given `vis_text`.
///
/// This handles:
/// - Simple paths: `use foo::Bar` → `"Bar"`
/// - Nested trees: `use foo::{Bar, Baz}` → `"Bar"`, `"Baz"`
/// - Wildcards: `use foo::*` → `"*"`
/// - Self shortcuts: `use foo::{self, Bar}` → `"foo"` (last segment), `"Bar"`
fn collect_use_leaf_names(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    vis_text: &str,
    out: &mut HashMap<String, String>,
) {
    match node.kind() {
        "use_list" => {
            // use_list ::= '{' (use_tree (',' use_tree)*)? '}'
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.kind() != "{" && child.kind() != "}" && child.kind() != "," {
                    collect_use_leaf_names(&child, source, vis_text, out);
                }
            }
        }
        "use_as_clause" => {
            // use_as_clause ::= use_tree 'as' identifier
            // The local alias is what callers refer to, so record that.
            if let Some(alias) = node.child_by_field_name("alias") {
                if let Ok(text) = alias.utf8_text(source) {
                    out.insert(text.to_owned(), vis_text.to_owned());
                }
            }
        }
        "scoped_use_list" => {
            // scoped_use_list ::= use_tree '::' use_list
            // Recurse into the use_list part.
            if let Some(list) = node.child_by_field_name("list") {
                collect_use_leaf_names(&list, source, vis_text, out);
            }
        }
        "use_wildcard" => {
            out.insert("*".to_owned(), vis_text.to_owned());
        }
        "identifier" | "self" => {
            if let Ok(text) = node.utf8_text(source) {
                out.insert(text.to_owned(), vis_text.to_owned());
            }
        }
        "scoped_identifier" => {
            // scoped_identifier ::= path '::' name
            // The leaf is the `name` field.
            if let Some(name) = node.child_by_field_name("name") {
                if let Ok(text) = name.utf8_text(source) {
                    out.insert(text.to_owned(), vis_text.to_owned());
                }
            }
        }
        _ => {
            // For any other node kind, walk children to find identifiers.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                collect_use_leaf_names(&child, source, vis_text, out);
            }
        }
    }
}
