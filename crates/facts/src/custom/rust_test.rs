//! `RustTestDetector` — detects test modules and `#[test]` functions in Rust files.
//!
//! Walks the tree-sitter Rust AST and produces two annotations:
//!
//! - `"rust.has_test_module"` (`bool`) — `true` when the file contains at least
//!   one `#[cfg(test)] mod ... { ... }` block.
//! - `"rust.test_fn_count"` (`u32`) — total count of `#[test]` function items
//!   anywhere in the file (including inside test modules).
//!
//! These annotations enable downstream tools to quickly identify test files
//! without re-parsing the source.

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector,
};

/// Typed annotation key for whether the file contains a `#[cfg(test)] mod` block.
///
/// The value is a `bool`. Consumers look this up on `FileFact::annotations` to
/// decide whether the file participates in test execution.
pub const RUST_HAS_TEST_MODULE: AnnotationKey<bool> =
    AnnotationKey::new("rust.has_test_module", TypeTag::Bool);

/// Typed annotation key for the count of `#[test]` functions in the file.
///
/// The value is a `u32`. A count of zero means no test functions were found.
pub const RUST_TEST_FN_COUNT: AnnotationKey<u32> =
    AnnotationKey::new("rust.test_fn_count", TypeTag::U32);

/// The languages handled by `RustTestDetector`.
///
/// Only Rust files are processed; all other languages short-circuit to
/// `CollectorOutput::default()`.
static RUST_LANGUAGES: &[Language] = &[Language::Rust];

/// Detects `#[cfg(test)] mod` blocks and `#[test]` function items in Rust files.
///
/// Produces two annotations on `CollectorOutput`:
///
/// - `"rust.has_test_module"` — `true` when at least one top-level `mod_item`
///   with an inline body is preceded by a `#[cfg(test)]` attribute.
/// - `"rust.test_fn_count"` — total count of `function_item` nodes in the file
///   (at any nesting depth) that are immediately preceded by a `#[test]`
///   attribute.
///
/// Both annotations are always emitted when at least one signal is detected.
/// When no test signals are found, `CollectorOutput::default()` is returned
/// so the `FileFact` is not polluted with zero-value entries.
#[derive(Debug)]
pub struct RustTestDetector;

impl RustTestDetector {
    /// Creates a new `RustTestDetector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for RustTestDetector {
    /// Returns a new `RustTestDetector`.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for RustTestDetector {
    fn name(&self) -> &str {
        "RustTest"
    }

    fn languages(&self) -> &[Language] {
        RUST_LANGUAGES
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the tree-sitter Rust AST and produces test-related annotations.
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

        // Detect #[cfg(test)] mod blocks among top-level nodes.
        let has_test_module = detect_test_module(&root, source);

        // Count all #[test] function items anywhere in the file.
        let test_fn_count = count_test_fns(&root, source);

        if !has_test_module && test_fn_count == 0 {
            return CollectorOutput::default();
        }

        let mut output = CollectorOutput::default();
        output
            .annotations
            .set_typed(&RUST_HAS_TEST_MODULE, &has_test_module);
        output
            .annotations
            .set_typed(&RUST_TEST_FN_COUNT, &test_fn_count);
        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Returns `true` when the file has at least one top-level `#[cfg(test)] mod { ... }` block.
///
/// Scans top-level children of the `source_file` node for `mod_item` nodes that:
/// 1. Have an inline body (`body` field is present).
/// 2. Are immediately preceded by at least one `attribute_item` containing `#[cfg(test)]`.
fn detect_test_module(root: &tree_sitter::Node<'_>, source: &[u8]) -> bool {
    let top_level: Vec<tree_sitter::Node<'_>> = {
        let mut cur = root.walk();
        root.children(&mut cur).collect()
    };

    for (idx, child) in top_level.iter().enumerate() {
        if child.kind() != "mod_item" {
            continue;
        }
        // Skip file-based `mod foo;` declarations — they have no body.
        if child.child_by_field_name("body").is_none() {
            continue;
        }
        if has_cfg_test_attribute(&top_level, idx, source) {
            return true;
        }
    }
    false
}

/// Counts the total number of `#[test]` function items anywhere in the tree.
///
/// Performs a depth-first traversal over all nodes in the tree. For each
/// `function_item` node, checks whether any immediately preceding sibling
/// within the same parent is an `attribute_item` containing `#[test]`.
fn count_test_fns(root: &tree_sitter::Node<'_>, source: &[u8]) -> u32 {
    count_test_fns_in_node(root, source)
}

/// Recursively counts `#[test]` function items in `node` and all descendants.
fn count_test_fns_in_node(node: &tree_sitter::Node<'_>, source: &[u8]) -> u32 {
    let children: Vec<tree_sitter::Node<'_>> = {
        let mut cur = node.walk();
        node.children(&mut cur).collect()
    };

    let mut count = 0u32;
    for (idx, child) in children.iter().enumerate() {
        if child.kind() == "function_item" && has_test_attribute(&children, idx, source) {
            count += 1;
        }
        // Recurse into all children regardless of kind so test functions inside
        // mod blocks and impl blocks are counted.
        count += count_test_fns_in_node(child, source);
    }
    count
}

/// Returns `true` when the node at `idx` is immediately preceded by an
/// `attribute_item` containing `#[test]`.
///
/// Scans backward through contiguous `attribute_item` siblings looking for an
/// exact `#[test]` text match.
fn has_test_attribute(nodes: &[tree_sitter::Node<'_>], idx: usize, source: &[u8]) -> bool {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        let node = &nodes[i];
        if node.kind() != "attribute_item" {
            break;
        }
        if node
            .utf8_text(source)
            .map(|t| t.trim() == "#[test]")
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

/// Returns `true` when the `mod_item` at `idx` is immediately preceded by an
/// `attribute_item` containing `#[cfg(test)]`.
///
/// Scans backward through contiguous `attribute_item` siblings.
fn has_cfg_test_attribute(nodes: &[tree_sitter::Node<'_>], idx: usize, source: &[u8]) -> bool {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        let node = &nodes[i];
        if node.kind() != "attribute_item" {
            break;
        }
        if node
            .utf8_text(source)
            .map(|t| t.trim() == "#[cfg(test)]")
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}
