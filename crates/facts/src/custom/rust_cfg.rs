//! `RustCfgCollector` — propagates `#[cfg(test)]` from block `mod` bodies to imports.
//!
//! The Rust parser in `soll-parser` already annotates individual items with
//! `rust.cfg` when those items carry a direct `#[cfg(...)]` attribute (e.g.
//! `#[cfg(test)] use foo::Bar;`). However, Rust code commonly groups
//! test-only declarations inside an inline `mod` block:
//!
//! ```rust,ignore
//! #[cfg(test)]
//! mod tests {
//!     use super::*;
//!     use std::collections::HashMap;
//! }
//! ```
//!
//! In this pattern the `use` declarations inside the block carry **no** direct
//! `#[cfg]` — the condition is on the enclosing `mod`. `RustCfgCollector` detects
//! these block-level `#[cfg(test)]` mods and annotates every `use` inside them
//! with `rust.cfg = "test"` by merging entries into `annotations["rust.cfg"]`.

use std::collections::HashMap;

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Typed annotation key for cfg conditions on Rust specifiers.
///
/// The value is a `HashMap<String, String>` mapping each module specifier string
/// to its `#[cfg(...)]` condition string. This key is shared with the Rust parser
/// in `soll-parser` — this collector only adds entries not already present
/// (i.e. it handles the block-level inheritance case).
pub const RUST_CFG: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("rust.cfg", TypeTag::HashMapStringString);

/// The languages handled by `RustCfgCollector`.
///
/// Only Rust files are processed; all other languages short-circuit to
/// `CollectorOutput::default()`.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Annotates imports inside `#[cfg(test)]` block `mod` bodies with `rust.cfg = "test"`.
///
/// The tree-sitter Rust parser already records direct `#[cfg]` attributes on
/// individual `use_declaration` or `mod_item` nodes. This collector handles the
/// *inherited* case: when an entire inline `mod { ... }` block is gated with
/// `#[cfg(test)]`, every `use` statement inside that block implicitly carries
/// the same condition.
///
/// For each top-level `mod_item` node that:
/// 1. Has an inline body (i.e., is `mod tests { ... }` not `mod tests;`), **and**
/// 2. Is immediately preceded by an `attribute_item` containing `#[cfg(test)]`
///
/// …the collector walks the body, collects all `use_declaration` specifiers, and
/// emits them into `annotations["rust.cfg"]` with value `"test"`.
///
/// Only `#[cfg(test)]` is handled (not arbitrary cfg conditions) because test-only
/// import scoping is the primary use case for downstream tooling.
#[derive(Debug)]
pub struct RustCfgCollector;

impl RustCfgCollector {
    /// Creates a new `RustCfgCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustCfgCollector {
    /// Returns a new `RustCfgCollector`.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for RustCfgCollector {
    fn name(&self) -> &str {
        "RustCfg"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the tree-sitter Rust AST and annotates imports inside `#[cfg(test)]`
    /// block `mod` bodies with `rust.cfg = "test"`.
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

        // Collect top-level children into a Vec so we can inspect preceding
        // siblings when checking for attribute_item nodes.
        let top_level: Vec<tree_sitter::Node<'_>> = {
            let mut cur = root.walk();
            root.children(&mut cur).collect()
        };

        let mut cfg_map: HashMap<String, String> = HashMap::new();

        for (idx, child) in top_level.iter().enumerate() {
            if child.kind() != "mod_item" {
                continue;
            }
            // Only process inline mod blocks (those with a body).
            if child.child_by_field_name("body").is_none() {
                continue;
            }
            // Check whether this mod is immediately preceded by #[cfg(test)].
            if !has_cfg_test_attribute(&top_level, idx, source) {
                continue;
            }
            // Walk the body and collect all use_declaration specifiers.
            if let Some(body) = child.child_by_field_name("body") {
                collect_use_specifiers_in_block(&body, source, &mut cfg_map);
            }
        }

        if cfg_map.is_empty() {
            return CollectorOutput::default();
        }

        let mut output = CollectorOutput::default();
        // Merge the inherited cfg entries into the annotation.
        // Any entry already present from the parser's direct-attribute pass
        // is left unchanged — only new (inherited) entries are inserted.
        let existing: HashMap<String, String> =
            output.annotations.get_typed(&RUST_CFG).unwrap_or_default();
        let mut merged = existing;
        for (k, v) in cfg_map {
            merged.entry(k).or_insert(v);
        }
        output.annotations.set_typed(&RUST_CFG, &merged);
        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Returns `true` when the `mod_item` at `idx` is immediately preceded by
/// one or more `attribute_item` nodes containing `#[cfg(test)]`.
///
/// Scans backward from `idx - 1` through contiguous `attribute_item` siblings.
/// Stops at the first non-attribute node or the beginning of the list.
fn has_cfg_test_attribute(nodes: &[tree_sitter::Node<'_>], idx: usize, source: &[u8]) -> bool {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        let node = &nodes[i];
        if node.kind() != "attribute_item" {
            break;
        }
        if node_text(node, source).map(is_cfg_test).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Returns `true` when `text` represents a `#[cfg(test)]` attribute.
///
/// Matches the literal text `#[cfg(test)]` after stripping surrounding
/// whitespace. This is intentionally strict — only the exact `#[cfg(test)]`
/// form triggers inheritance; compound conditions like `#[cfg(all(test, ...))]`
/// are not handled.
fn is_cfg_test(text: &str) -> bool {
    text.trim() == "#[cfg(test)]"
}

/// Walks all `use_declaration` nodes inside a `declaration_list` (mod body)
/// and inserts their leaf specifiers into `cfg_map` with value `"test"`.
///
/// Only the final identifier segments of each use path are stored as keys —
/// consistent with how `soll-parser` builds `rust.cfg` for directly-annotated
/// declarations.
fn collect_use_specifiers_in_block(
    block: &tree_sitter::Node<'_>,
    source: &[u8],
    cfg_map: &mut HashMap<String, String>,
) {
    let mut cursor = block.walk();
    for child in block.children(&mut cursor) {
        if child.kind() == "use_declaration" {
            if let Some(arg) = child.child_by_field_name("argument") {
                collect_use_tree_specifiers(&arg, source, "", cfg_map);
            }
        }
    }
}

/// Recursively extracts leaf specifier strings from a `use_tree` node and
/// inserts them into `cfg_map` with value `"test"`.
///
/// Mirrors the flattening logic used in `soll-parser`'s `extract_use_tree`
/// so the keys produced here are consistent with the keys produced there.
fn collect_use_tree_specifiers(
    node: &tree_sitter::Node<'_>,
    source: &[u8],
    prefix: &str,
    cfg_map: &mut HashMap<String, String>,
) {
    match node.kind() {
        "use_as_clause" => {
            // `foo as Bar` — use the alias as the specifier key.
            if let Some(alias_node) = node.child_by_field_name("alias") {
                if let Some(alias) = node_text(&alias_node, source) {
                    cfg_map.insert(alias.to_owned(), "test".to_owned());
                }
            }
        }
        "use_wildcard" => {
            // `use foo::*` — use the prefix as the specifier key.
            if !prefix.is_empty() {
                cfg_map.insert(prefix.to_owned(), "test".to_owned());
            }
        }
        "scoped_use_list" => {
            // `foo::{a, b}` — resolve each child use_tree relative to the path.
            let path_text = node
                .child_by_field_name("path")
                .and_then(|p| node_text(&p, source))
                .unwrap_or("");
            let new_prefix = build_prefix(prefix, path_text);
            if let Some(list) = node.child_by_field_name("list") {
                let mut cursor = list.walk();
                for child in list.children(&mut cursor) {
                    if child.is_named() {
                        collect_use_tree_specifiers(&child, source, &new_prefix, cfg_map);
                    }
                }
            }
        }
        "use_list" => {
            // `{a, b, c}` — iterate children.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.is_named() {
                    collect_use_tree_specifiers(&child, source, prefix, cfg_map);
                }
            }
        }
        "scoped_identifier" | "identifier" | "use_declaration" => {
            // Leaf path or simple identifier — derive the specifier from the
            // last segment.
            let text = node_text(node, source).unwrap_or("");
            let segment = last_segment(text);
            let key = build_prefix(prefix, segment);
            if !key.is_empty() {
                cfg_map.insert(key, "test".to_owned());
            }
        }
        _ => {
            // For unrecognised node kinds, recurse into named children so we
            // don't silently drop specifiers from future grammar changes.
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                if child.is_named() {
                    collect_use_tree_specifiers(&child, source, prefix, cfg_map);
                }
            }
        }
    }
}

/// Returns the UTF-8 text of a tree-sitter node as a `&str`, or `None` if the
/// node's byte range is not valid UTF-8.
fn node_text<'a>(node: &tree_sitter::Node<'_>, source: &'a [u8]) -> Option<&'a str> {
    node.utf8_text(source).ok()
}

/// Returns the last `::` segment of a path string.
///
/// `"std::collections::HashMap"` → `"HashMap"`.
/// `"HashMap"` → `"HashMap"`.
fn last_segment(path: &str) -> &str {
    path.rsplit("::").next().unwrap_or(path)
}

/// Composes a prefix and a new segment into a `prefix::segment` key.
///
/// When `prefix` is empty, returns `segment` unchanged; otherwise returns
/// `"prefix::segment"`.
fn build_prefix(prefix: &str, segment: &str) -> String {
    if prefix.is_empty() {
        segment.to_owned()
    } else if segment.is_empty() {
        prefix.to_owned()
    } else {
        format!("{}::{}", prefix, segment)
    }
}
