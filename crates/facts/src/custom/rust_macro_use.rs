//! `RustMacroUseCollector` — detects `#[macro_use]` on mod and extern crate declarations.
//!
//! Walks the tree-sitter Rust AST looking for `mod_item` and
//! `extern_crate_declaration` nodes that are preceded by an `attribute_item`
//! containing `macro_use`. For each detected pattern the collector emits an
//! [`ImportAction::Add`] to inject a synthetic import edge and stores
//! `rust.kind[specifier] = "MacroUse"` in the output annotations.

use std::collections::HashMap;

use soll_core::{
    category::Language, AnnotationKey, DiagnosticBag, Interner, ModuleSpecifier, Span, TypeTag,
};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// The languages handled by `RustMacroUseCollector`.
///
/// Only Rust files are processed; all other languages short-circuit to
/// `CollectorOutput::default()`.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Typed annotation key for the `rust.kind` annotation.
///
/// The value is a `HashMap<String, String>` mapping each macro_use specifier
/// string to `"MacroUse"`, so downstream tools can identify which import edges
/// were synthesised by this collector. Uses the same key name and type tag as
/// the parser's `RUST_KIND` key, but defined locally because the parser's
/// constant is private.
pub(crate) const RUST_KIND: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.kind", TypeTag::HashMapStringString);

/// Detects `#[macro_use]` attributes on `mod` and `extern crate` declarations.
///
/// When Rust code uses `#[macro_use]` on a module or extern crate, macros
/// defined in that module/crate are exported into the current scope. This
/// relationship is invisible to the static import extractor (`RustParser`)
/// because no explicit `use` path names the dependency. This collector
/// synthesises the missing import edge so the graph accurately reflects the
/// compile-time dependency.
///
/// For each detected `#[macro_use]` item:
/// - Emits `ImportAction::Add { span }` for the module/crate name specifier.
/// - Records `rust.kind[name] = "MacroUse"` in output annotations.
#[derive(Debug)]
pub struct RustMacroUseCollector;

impl RustMacroUseCollector {
    /// Creates a new `RustMacroUseCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustMacroUseCollector {
    /// Returns a new `RustMacroUseCollector`.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for RustMacroUseCollector {
    fn name(&self) -> &str {
        "RustMacroUse"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the Rust tree-sitter AST to find `#[macro_use]` patterns.
    ///
    /// Returns `CollectorOutput::default()` for non-Rust AST variants so the
    /// collector is safe to register in a mixed-language pipeline.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Only handle the Rust variant; skip everything else.
        let tree = match &ctx.ast {
            AstContext::Rust { tree } => tree,
            _ => return CollectorOutput::default(),
        };

        let source = ctx.source.as_bytes();
        let root = tree.root_node();

        // Collect top-level children into a Vec so we can look back at
        // preceding siblings when inspecting each item for `#[macro_use]`.
        let top_level: Vec<tree_sitter::Node<'_>> = {
            let mut cur = root.walk();
            root.children(&mut cur).collect()
        };

        let mut output = CollectorOutput::default();
        let mut rust_kinds: HashMap<String, String> = HashMap::new();

        for (idx, child) in top_level.iter().enumerate() {
            let span = Span {
                start: child.start_byte() as u32,
                end: child.end_byte() as u32,
            };

            match child.kind() {
                "mod_item" => {
                    // Only file-based `mod foo;` (no body) can carry `#[macro_use]`.
                    if child.child_by_field_name("body").is_some() {
                        // Inline mod block — check its children for nested visibility,
                        // but `#[macro_use]` on inline mods is not meaningful here.
                        continue;
                    }
                    if let Some(name_node) = child.child_by_field_name("name") {
                        if let Ok(name) = name_node.utf8_text(source) {
                            if has_preceding_macro_use(&top_level, idx, source) {
                                let specifier = ModuleSpecifier::new(interner.intern(name));
                                output
                                    .import_actions
                                    .insert(specifier, ImportAction::Add { span });
                                rust_kinds.insert(name.to_owned(), "MacroUse".to_owned());
                            }
                        }
                    }
                }
                "extern_crate_declaration" => {
                    if let Some(name_node) = child.child_by_field_name("name") {
                        if let Ok(name) = name_node.utf8_text(source) {
                            if has_preceding_macro_use(&top_level, idx, source) {
                                let specifier = ModuleSpecifier::new(interner.intern(name));
                                output
                                    .import_actions
                                    .insert(specifier, ImportAction::Add { span });
                                rust_kinds.insert(name.to_owned(), "MacroUse".to_owned());
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        if !rust_kinds.is_empty() {
            output.annotations.set_map(&RUST_KIND, &rust_kinds);
        }

        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Returns `true` when the item at `idx` is immediately preceded by one or
/// more contiguous `attribute_item` siblings that include `#[macro_use]`.
///
/// "Immediately preceded" means the scan only crosses contiguous
/// `attribute_item` nodes — it stops at the first non-attribute sibling.
/// This mirrors the behaviour of the Rust compiler, where attribute items
/// must be adjacent to the item they annotate.
fn has_preceding_macro_use(siblings: &[tree_sitter::Node<'_>], idx: usize, source: &[u8]) -> bool {
    // Scan backwards from idx-1, collecting only contiguous attribute_item nodes.
    for attr_node in siblings[..idx].iter().rev() {
        if attr_node.kind() != "attribute_item" {
            break;
        }
        if attribute_contains_macro_use(attr_node, source) {
            return true;
        }
    }
    false
}

/// Returns `true` when the given `attribute_item` node contains `macro_use`.
///
/// In the tree-sitter Rust grammar:
/// - `attribute_item ::= '#' '[' attribute ']'`
/// - `attribute ::= identifier | identifier token_tree`
///
/// A simple marker attribute like `#[macro_use]` has an `attribute` node whose
/// first named child is an `identifier` with text `"macro_use"`. We match on
/// that identifier text rather than using `child_by_field_name("path")` because
/// the `path` field is not used by tree-sitter-rust 0.24 for simple single-word
/// attributes.
fn attribute_contains_macro_use(attr_item: &tree_sitter::Node<'_>, source: &[u8]) -> bool {
    // attribute_item ::= '#' '[' attribute ']'
    let mut cursor = attr_item.walk();
    for child in attr_item.children(&mut cursor) {
        if child.kind() == "attribute" {
            // The first named child of a simple attribute is an identifier
            // holding the attribute name.
            let mut attr_cursor = child.walk();
            for attr_child in child.children(&mut attr_cursor) {
                if attr_child.kind() == "identifier" {
                    if attr_child.utf8_text(source).ok() == Some("macro_use") {
                        return true;
                    }
                    // Only the first identifier is the name; stop after it.
                    break;
                }
            }
        }
    }
    false
}
