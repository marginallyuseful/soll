//! `RustTestDetector` — detects test modules and `#[test]` functions in Rust files.
//!
//! Walks the tree-sitter Rust AST and produces two annotations:
//!
//! - `"rust.has_test_module"` (`bool`) — `true` when the file contains at least
//!   one `#[cfg(test)] mod ... { ... }` block.
//! - `"rust.test_fn_count"` (`u32`) — total count of test function items
//!   anywhere in the file (including inside test modules).
//! - `"rust.macro_test_count"` (`u32`) — count of test attributes inside
//!   macro bodies and macro invocations, where no function item is visible.
//!
//! An attribute is a test attribute when the last segment of its path is `test`,
//! `rstest`, `test_case` or `wasm_bindgen_test`. This covers `#[test]`,
//! `#[tokio::test]`, `#[rstest]`, `#[test_case(..)]` and `#[wasm_bindgen_test]`.
//! `#[cfg_attr(<predicate>, ..)]` is a test attribute when any attribute after the
//! predicate is one. A path such as `cfg`, `contest` or `tokio::main` is not a test
//! attribute.
//! - `"rust.test_macro_defs"` (`Vec<String>`) — names of `macro_rules!`
//!   definitions whose body holds a `#[test]` attribute.
//! - `"rust.item_macro_calls"` (`Vec<String>`) — names of macros invoked at item
//!   position, so that a consumer can match them to test macros of other files.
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

/// Typed annotation key for the count of `#[test]` attributes inside macro token trees.
///
/// The value is a `u32`. It covers `macro_rules!` bodies and macro invocations such
/// as `proptest!`, where the tree has no `function_item` for the test.
pub const RUST_MACRO_TEST_COUNT: AnnotationKey<u32> =
    AnnotationKey::new("rust.macro_test_count", TypeTag::U32);

/// Typed annotation key for the names of `macro_rules!` definitions that generate tests.
///
/// The value is a sorted `Vec<String>` without duplicates.
pub const RUST_TEST_MACRO_DEFS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("rust.test_macro_defs", TypeTag::VecString);

/// Typed annotation key for the names of macros invoked at item position.
///
/// The value is a sorted `Vec<String>` without duplicates. A scoped path such as
/// `crate::gen_tests!` is recorded by its last segment.
pub const RUST_ITEM_MACRO_CALLS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("rust.item_macro_calls", TypeTag::VecString);

/// Typed annotation key for a Rust source file that is above the parse limit.
///
/// The value is a `bool`. The extractor sets it without running the detector, so the
/// file has no test annotation. A consumer treats the file as one that can hold tests.
pub const RUST_OVERSIZED: AnnotationKey<bool> = AnnotationKey::new("rust.oversized", TypeTag::Bool);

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

        let macros = scan_macros(&root, source);

        let has_test_signal = has_test_module || test_fn_count > 0 || macros.test_count > 0;
        if !has_test_signal && macros.calls.is_empty() {
            return CollectorOutput::default();
        }

        let mut output = CollectorOutput::default();
        if has_test_signal {
            output
                .annotations
                .set(&RUST_HAS_TEST_MODULE, &has_test_module);
            output.annotations.set(&RUST_TEST_FN_COUNT, &test_fn_count);
        }
        if macros.test_count > 0 {
            output
                .annotations
                .set(&RUST_MACRO_TEST_COUNT, &macros.test_count);
        }
        if !macros.test_defs.is_empty() {
            output
                .annotations
                .set(&RUST_TEST_MACRO_DEFS, &macros.test_defs);
        }
        if !macros.calls.is_empty() {
            output
                .annotations
                .set(&RUST_ITEM_MACRO_CALLS, &macros.calls);
        }
        output
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct MacroScan {
    test_count: u32,
    test_defs: Vec<String>,
    calls: Vec<String>,
}

fn scan_macros(root: &tree_sitter::Node<'_>, source: &[u8]) -> MacroScan {
    let mut scan = MacroScan::default();
    scan_macros_in_node(root, source, &mut scan);
    scan.test_defs.sort();
    scan.test_defs.dedup();
    scan.calls.sort();
    scan.calls.dedup();
    scan
}

fn scan_macros_in_node(node: &tree_sitter::Node<'_>, source: &[u8], scan: &mut MacroScan) {
    match node.kind() {
        "token_tree" | "token_tree_pattern" | "token_repetition" | "token_repetition_pattern" => {
            scan.test_count += count_test_attribute_tokens(node, source);
        }
        "macro_definition" => {
            let before = scan.test_count;
            scan_children(node, source, scan);
            if scan.test_count > before {
                if let Some(name) = node
                    .child_by_field_name("name")
                    .and_then(|n| n.utf8_text(source).ok())
                {
                    scan.test_defs.push(name.to_owned());
                }
            }
            return;
        }
        "macro_invocation" => {
            let item_position = is_item_position(node);
            if item_position {
                if let Some(name) = node
                    .child_by_field_name("macro")
                    .and_then(|n| n.utf8_text(source).ok())
                    .and_then(|path| path.rsplit("::").next())
                {
                    scan.calls.push(name.trim().to_owned());
                }
            }
        }
        _ => {}
    }
    scan_children(node, source, scan);
}

fn is_item_position(invocation: &tree_sitter::Node<'_>) -> bool {
    let mut parent = invocation.parent();
    if parent.is_some_and(|p| p.kind() == "expression_statement") {
        parent = parent.and_then(|p| p.parent());
    }
    parent.is_some_and(|p| matches!(p.kind(), "source_file" | "declaration_list"))
}

fn scan_children(node: &tree_sitter::Node<'_>, source: &[u8], scan: &mut MacroScan) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        scan_macros_in_node(&child, source, scan);
    }
}

fn count_test_attribute_tokens(tree: &tree_sitter::Node<'_>, source: &[u8]) -> u32 {
    let children: Vec<tree_sitter::Node<'_>> = {
        let mut cursor = tree.walk();
        tree.children(&mut cursor).collect()
    };
    let mut count = 0;
    for pair in children.windows(2) {
        let [hash, bracket] = pair else { continue };
        let is_test = hash.kind() == "#"
            && bracket.kind() == "token_tree"
            && bracket
                .utf8_text(source)
                .ok()
                .and_then(bracketed_content)
                .is_some_and(is_test_attribute_content);
        if is_test {
            count += 1;
        }
    }
    count
}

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

/// Returns `true` when the node at `idx` is immediately preceded by a test
/// `attribute_item`.
///
/// Scans backward through contiguous `attribute_item` siblings. An attribute is a
/// test attribute when the last segment of its path is `test`, `rstest`, `test_case`
/// or `wasm_bindgen_test`, or when it is a `cfg_attr` of such an attribute, as in
/// `#[test]`, `#[tokio::test(flavor = "multi_thread")]`, `#[rstest]`,
/// `#[test_case(1, 2)]`, `#[wasm_bindgen_test]` and `#[cfg_attr(test, tokio::test)]`.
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
            .ok()
            .and_then(|text| text.trim().strip_prefix('#'))
            .and_then(bracketed_content)
            .is_some_and(is_test_attribute_content)
        {
            return true;
        }
    }
    false
}

fn bracketed_content(text: &str) -> Option<&str> {
    text.trim()
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
}

const TEST_ATTRIBUTE_NAMES: [&str; 4] = ["test", "rstest", "test_case", "wasm_bindgen_test"];

fn attribute_path(content: &str) -> (String, &str) {
    let path_end = content.find(['(', '=', '[', '{']).unwrap_or(content.len());
    let path = content[..path_end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (path, &content[path_end..])
}

fn is_test_attribute_content(content: &str) -> bool {
    let (path, rest) = attribute_path(content.trim());
    if path == "cfg_attr" {
        return cfg_attr_arguments(rest)
            .skip(1)
            .any(is_test_attribute_content);
    }
    path.rsplit("::")
        .next()
        .is_some_and(|last| TEST_ATTRIBUTE_NAMES.contains(&last))
}

fn cfg_attr_arguments(rest: &str) -> impl Iterator<Item = &str> {
    let inner = rest
        .trim()
        .strip_prefix('(')
        .and_then(|text| text.strip_suffix(')'))
        .unwrap_or("");
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, c) in inner.char_indices() {
        if in_string {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&inner[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    parts.into_iter()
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
