//! Tree-sitter parse wrapper.
//!
//! Selects the TypeScript or TSX grammar based on [`Language`], parses the
//! source, and rejects any tree containing tree-sitter `ERROR` nodes. Returning
//! a parse error early prevents downstream stages from operating on a tree
//! whose structure we cannot trust.

use tree_sitter::{Parser, Tree};

use crate::error::{ParseSide, StripError};
use crate::options::Language;

/// Parses `source` with the grammar selected by `language`. Returns the parsed
/// tree on success.
///
/// This is a convenience wrapper around [`parse_with_side`] that defaults
/// `side` to [`ParseSide::After`]. Use it in contexts where the caller has not
/// yet differentiated between buffers (e.g. single-buffer pipelines or tests).
/// Callers that know which buffer they are parsing should call
/// [`parse_with_side`] directly so that any [`StripError`] carries the correct
/// buffer identity for diagnostics.
pub fn parse(source: &[u8], language: Language) -> Result<Tree, StripError> {
    parse_with_side(source, language, ParseSide::After)
}

/// Same as [`parse`], but tags the error with `side` for diagnostics.
pub fn parse_with_side(
    source: &[u8],
    language: Language,
    side: ParseSide,
) -> Result<Tree, StripError> {
    let mut parser = Parser::new();
    let lang = match language {
        Language::Typescript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
    };
    parser
        .set_language(&lang)
        .expect("tree-sitter language must load");

    let tree = parser.parse(source, None).ok_or(StripError::ParseFailed {
        side,
        byte_offset: 0,
    })?;

    if let Some(err_node) = first_error_node(&tree) {
        return Err(StripError::ParseFailed {
            side,
            byte_offset: err_node.start_byte(),
        });
    }
    Ok(tree)
}

/// Walks `tree` and returns the first `ERROR` or missing node, if any.
fn first_error_node(tree: &Tree) -> Option<tree_sitter::Node<'_>> {
    let root = tree.root_node();
    if !root.has_error() {
        return None;
    }
    let mut cursor = root.walk();
    walk(&mut cursor)
}

/// Recursively searches the subtree rooted at the cursor's current node for
/// the first `ERROR` or missing node.
///
/// **Cursor invariant:** this function always returns with the cursor
/// positioned on the same node it was called with. Every `goto_first_child` or
/// `goto_next_sibling` descent is paired with a `goto_parent` call before
/// returning, which is what makes the recursive structure correct.
fn walk<'a>(cursor: &mut tree_sitter::TreeCursor<'a>) -> Option<tree_sitter::Node<'a>> {
    let node = cursor.node();
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    if cursor.goto_first_child() {
        loop {
            if let Some(found) = walk(cursor) {
                cursor.goto_parent();
                return Some(found);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    None
}
