//! Canonical view — projects a tree-sitter CST into a flat token stream that
//! drops trivia (whitespace, blank lines, BOM) and optionally drops comments.
//!
//! Subsequent tasks add formatter-equivalence normalization (Task 4) and
//! comment handling (Task 5). This task ships only the trivia layer.

use tree_sitter::{Node, Tree, TreeCursor};

/// One token in the canonical stream. Each token records the byte range of the
/// originating CST node so [`crate::pair_walk`] can map back from a "same"
/// classification to a byte range in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalToken {
    /// What kind of token this is. Equality on `CanonicalKind` is the basic
    /// "same / different" test in the pair walk.
    pub kind: CanonicalKind,
    /// Byte range of the originating CST node in the source buffer this token
    /// came from. Half-open: `[start, end)`.
    pub source_range: (usize, usize),
}

/// Canonical token kind. Leaf kinds carry their canonical literal value
/// (string contents, number value as bytes, identifier name) so equality
/// compares both shape and content. Branch kinds carry the tree-sitter node
/// kind id as their identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalKind {
    /// Identifier, property name, type name, etc. Carries the identifier text.
    Identifier(Vec<u8>),
    /// String / template-without-expressions / numeric literal. Carries the
    /// canonical literal bytes (e.g. quote style stripped for strings).
    Literal(Vec<u8>),
    /// Branch node — carries the tree-sitter node-kind name (e.g.
    /// `"variable_declaration"`).
    Branch(&'static str),
    /// Punctuation or keyword that contributes to AST identity (e.g. `if`,
    /// `=>`, `=`). Carries the token text.
    Punct(&'static str),
}

/// Result of canonicalising a tree.
#[derive(Debug, Clone)]
pub struct CanonicalStream {
    pub tokens: Vec<CanonicalToken>,
}

/// Projects `tree` into the canonical stream.
///
/// `strip_comments` controls level-3 stripping: when `true`, comment nodes are
/// dropped entirely; when `false`, comments are emitted as a single `Punct`
/// token carrying the comment node's kind (`"comment"` or `"html_comment"`),
/// since the TS grammar represents comments as leaf nodes whose content is
/// not navigated further.
pub fn canonicalize(tree: &Tree, source: &[u8], strip_comments: bool) -> CanonicalStream {
    let mut tokens = Vec::new();
    let mut cursor = tree.walk();
    visit(&mut cursor, source, strip_comments, &mut tokens);
    CanonicalStream { tokens }
}

/// Recursive visitor over the tree-sitter cursor. Cursor invariant: this
/// function is always called with the cursor positioned on the node to visit
/// and never moves the cursor on the early-return paths (trivia, leaf, comment
/// when stripped). On the branch path it descends with `goto_first_child` and
/// pairs the descent with a single `goto_parent` before returning, so callers'
/// surrounding loops always see the cursor back on the originally-visited node.
fn visit(
    cursor: &mut TreeCursor<'_>,
    source: &[u8],
    strip_comments: bool,
    tokens: &mut Vec<CanonicalToken>,
) {
    let node = cursor.node();

    // Skip pure whitespace-equivalent nodes the grammar exposes.
    if is_trivia(node) {
        return;
    }

    // Comments are emitted only when `strip_comments == false`. When stripped,
    // the comment node and its children are skipped entirely so the surrounding
    // canonical stream behaves as if the comment never existed.
    if is_comment_node(node) {
        if strip_comments {
            return;
        }
        emit_leaf(node, source, tokens);
        return;
    }

    if is_leaf(node) {
        emit_leaf(node, source, tokens);
        return;
    }

    // Branch — emit our own marker, then visit children.
    tokens.push(CanonicalToken {
        kind: CanonicalKind::Branch(static_kind(node)),
        source_range: (node.start_byte(), node.end_byte()),
    });
    if cursor.goto_first_child() {
        loop {
            visit(cursor, source, strip_comments, tokens);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
}

fn is_trivia(node: Node<'_>) -> bool {
    // tree-sitter's TS grammar does not normally expose whitespace as nodes;
    // any zero-width or named-empty node is treated as trivia defensively.
    node.start_byte() == node.end_byte()
}

fn is_comment_node(node: Node<'_>) -> bool {
    matches!(node.kind(), "comment" | "html_comment")
}

fn is_leaf(node: Node<'_>) -> bool {
    node.child_count() == 0 && node.start_byte() != node.end_byte()
}

fn emit_leaf(node: Node<'_>, source: &[u8], tokens: &mut Vec<CanonicalToken>) {
    let bytes = &source[node.start_byte()..node.end_byte()];
    let kind = match node.kind() {
        "identifier"
        | "type_identifier"
        | "property_identifier"
        | "shorthand_property_identifier" => CanonicalKind::Identifier(bytes.to_vec()),
        "string" | "template_string" | "number" | "regex" => {
            // Real literal canonicalisation lands in Task 4. For now we keep
            // the raw bytes — whitespace/BOM tests pass because trivia is
            // already stripped above.
            CanonicalKind::Literal(bytes.to_vec())
        }
        kind => CanonicalKind::Punct(static_kind_str(kind)),
    };
    tokens.push(CanonicalToken {
        kind,
        source_range: (node.start_byte(), node.end_byte()),
    });
}

/// Returns a `'static` interned kind name for branch nodes. tree-sitter's
/// node-kind strings are `&'static str` already, so this is the identity
/// function — wrapped to make the contract explicit at the type level.
fn static_kind(node: Node<'_>) -> &'static str {
    static_kind_str(node.kind())
}

fn static_kind_str(s: &'static str) -> &'static str {
    s
}
