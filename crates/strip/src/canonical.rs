//! Canonical view — projects a tree-sitter CST into a flat token stream that
//! drops trivia (whitespace, blank lines, BOM) and optionally drops comments.
//!
//! The canonical stream normalises formatter-introduced surface differences so
//! that two files which differ only in quote style, trailing commas, optional
//! parentheses, trailing semicolons, or line-wrapping compare as equal.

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

    // ── Transparent branch rules ────────────────────────────────────────────
    //
    // These nodes are treated as transparent: we do NOT push a Branch token
    // for them and we DO NOT recurse normally. Instead we selectively visit
    // or skip their children.

    // Quote-style normalisation: `"string"` has children `'`/`"` + fragments
    // + closing quote. We emit a single Literal containing only the content
    // bytes (string_fragment children), discarding the quote characters.
    if node.kind() == "string" {
        let content = collect_string_content(node, source);
        tokens.push(CanonicalToken {
            kind: CanonicalKind::Literal(content),
            source_range: (node.start_byte(), node.end_byte()),
        });
        return;
    }

    // Template literals: `"template_string"` has the same structure as
    // `"string"` when there are no substitutions. With substitutions we fall
    // through to the regular branch path so the structure is preserved.
    if node.kind() == "template_string" && !has_template_substitution(node) {
        let content = collect_string_content(node, source);
        tokens.push(CanonicalToken {
            kind: CanonicalKind::Literal(content),
            source_range: (node.start_byte(), node.end_byte()),
        });
        return;
    }

    // Parenthesized expressions like `((1 + 2))` normalise to `(1 + 2)`.
    // We skip the outer `(` and `)` and recurse transparently into the inner
    // expression, so redundant grouping layers are flattened away.
    if node.kind() == "parenthesized_expression" {
        if cursor.goto_first_child() {
            loop {
                let child = cursor.node();
                if !matches!(child.kind(), "(" | ")") {
                    visit(cursor, source, strip_comments, tokens);
                }
                if !cursor.goto_next_sibling() {
                    break;
                }
            }
            cursor.goto_parent();
        }
        return;
    }

    // Single-parameter `formal_parameters` like `(x) => ...` normalise to
    // the bare identifier, matching the unparenthesised form `x => ...`.
    // The surrounding `(`, `)`, any `,`, and the `required_parameter` branch
    // wrapper are all dropped — we recurse only into its identifier child so
    // the canonical stream looks identical to the un-parenthesised `x => ...`
    // form where the parameter is a bare identifier.
    if node.kind() == "formal_parameters" && single_required_param(node) {
        // The single named child is a `required_parameter` branch; unwrap it
        // to emit just its identifier child.
        if let Some(param) = node.named_child(0) {
            let mut param_cursor = param.walk();
            if param_cursor.goto_first_child() {
                loop {
                    visit(&mut param_cursor, source, strip_comments, tokens);
                    if !param_cursor.goto_next_sibling() {
                        break;
                    }
                }
            }
        }
        return;
    }

    // ── Regular branch ───────────────────────────────────────────────────────

    // Branch — emit our own marker, then visit children.
    tokens.push(CanonicalToken {
        kind: CanonicalKind::Branch(static_kind(node)),
        source_range: (node.start_byte(), node.end_byte()),
    });
    // Capture the index right after the Branch token so strip_trailing_commas
    // can scan only the children of this node.
    let branch_start = tokens.len();
    if cursor.goto_first_child() {
        loop {
            visit(cursor, source, strip_comments, tokens);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    strip_trailing_commas(tokens, branch_start);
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
    // Drop trailing semicolons entirely — ASI makes them equivalent to
    // their absence.
    if node.kind() == ";" {
        return;
    }
    let bytes = &source[node.start_byte()..node.end_byte()];
    let kind = match node.kind() {
        "identifier"
        | "type_identifier"
        | "property_identifier"
        | "shorthand_property_identifier" => CanonicalKind::Identifier(bytes.to_vec()),
        "number" => CanonicalKind::Literal(canonicalise_number(bytes)),
        "regex" => CanonicalKind::Literal(bytes.to_vec()),
        // Note: "string" and "template_string" are branch nodes in the
        // tree-sitter TS grammar (they have quote-char children), so they are
        // handled transparently in `visit`, not here.
        kind => CanonicalKind::Punct(static_kind_str(kind)),
    };
    tokens.push(CanonicalToken {
        kind,
        source_range: (node.start_byte(), node.end_byte()),
    });
}

/// Removes trailing commas that appear immediately before a closing bracket
/// within the children of a single branch node. Only looks at tokens starting
/// from `branch_start` so parent-scope tokens are never touched.
///
/// Example: `[1, 2, 3,]` → after stripping: `[1, 2, 3]`
fn strip_trailing_commas(tokens: &mut Vec<CanonicalToken>, branch_start: usize) {
    let mut i = branch_start;
    while i + 1 < tokens.len() {
        let is_comma = matches!(&tokens[i].kind, CanonicalKind::Punct(","));
        let next_is_close = matches!(
            &tokens[i + 1].kind,
            CanonicalKind::Punct(")")
                | CanonicalKind::Punct("]")
                | CanonicalKind::Punct("}")
                | CanonicalKind::Punct(">")
        );
        if is_comma && next_is_close {
            tokens.remove(i);
        } else {
            i += 1;
        }
    }
}

/// Collects the string content bytes from a `string` or `template_string`
/// branch node by concatenating all `string_fragment` children. The quote /
/// backtick delimiter children are ignored, so `'foo'`, `"foo"`, and `` `foo` ``
/// all produce the same canonical bytes `foo`.
fn collect_string_content(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let mut content = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "string_fragment" {
            content.extend_from_slice(&source[child.start_byte()..child.end_byte()]);
        }
    }
    content
}

/// Returns `true` if the `template_string` node contains at least one
/// `template_substitution` child (i.e. has `${...}` interpolation).
pub(crate) fn has_template_substitution(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "template_substitution" {
            return true;
        }
    }
    false
}

/// Returns `true` when the `formal_parameters` node contains exactly one
/// named child and that child is a `required_parameter`.
fn single_required_param(node: Node<'_>) -> bool {
    let named: Vec<_> = (0..node.named_child_count())
        .filter_map(|i| node.named_child(i))
        .collect();
    named.len() == 1 && named[0].kind() == "required_parameter"
}

/// Strips the outer quote characters (`'`, `"`) from a string literal's raw
/// bytes. Used as a helper when operating directly on raw source bytes rather
/// than walking the tree. Returns the inner bytes on success; returns the full
/// input bytes unchanged if the outer characters don't form a matching pair.
///
/// Exported for reuse by the pair-walk module (Task 7).
#[allow(dead_code)]
pub(crate) fn strip_string_quotes(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    if bytes.len() >= 2
        && (bytes[0] == b'\'' || bytes[0] == b'"')
        && bytes[0] == bytes[bytes.len() - 1]
    {
        bytes[1..bytes.len() - 1].to_vec()
    } else {
        bytes.to_vec()
    }
}

/// Strips the outer backtick characters from a template literal's raw bytes.
/// Used as a helper for raw-byte operations; returns inner bytes on success.
///
/// Exported for reuse by the pair-walk module (Task 7).
#[allow(dead_code)]
pub(crate) fn strip_template_backticks(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    if bytes.len() >= 2 && bytes[0] == b'`' && bytes[bytes.len() - 1] == b'`' {
        bytes[1..bytes.len() - 1].to_vec()
    } else {
        bytes.to_vec()
    }
}

/// Normalises a number literal by removing numeric separators (`_`), so that
/// `1_000_000` and `1000000` compare as equal. Hex/octal/binary prefixes and
/// decimal points are preserved as-is.
pub(crate) fn canonicalise_number(bytes: &[u8]) -> Vec<u8> {
    bytes.iter().copied().filter(|b| *b != b'_').collect()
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
