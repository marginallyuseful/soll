//! Tree-recursive pair-walk between two parsed trees.
//!
//! At each node pair:
//! 1. Compute a canonical shape (kind + leaf canonical value) for each side.
//! 2. If shapes differ, mark the *after* node's byte range as essential and
//!    stop recursing.
//! 3. If shapes match and the subtree is "fully matched" (no descendant
//!    differs), record one pairing for the whole pair and stop recursing.
//! 4. Otherwise, align children with a two-phase strategy: first use
//!    [`crate::lcs::patience_align`] over full content hashes to anchor
//!    identical subtrees, then pair remaining same-kind children in order
//!    and recurse pairwise, marking inserted-only-in-after children as
//!    essential.

use tree_sitter::{Node, Tree};

use crate::lcs::{patience_align, Pair};

/// Output of a pair-walk over two parsed trees.
#[derive(Debug, Clone)]
pub struct PairWalkOutput {
    /// Sorted non-overlapping byte ranges in the after file that contain
    /// essential edits.
    pub essential_ranges: Vec<(usize, usize)>,
    /// Pairings between unchanged after-byte ranges and their before-byte
    /// counterparts, sorted by after-side start byte. A pairing covers a
    /// fully-matched subtree — every byte inside its `after_range` is safe
    /// to source from the corresponding `before_range`.
    pub pairing: Vec<Pairing>,
}

/// One pairing between an after byte range and its before counterpart.
#[derive(Debug, Clone)]
pub struct Pairing {
    pub after_range: (usize, usize),
    pub before_range: (usize, usize),
}

/// Driver: takes both trees + sources + comment-stripping flag, produces the
/// merged output.
pub fn pair_walk(
    before_tree: &Tree,
    before_src: &[u8],
    after_tree: &Tree,
    after_src: &[u8],
    strip_comments: bool,
) -> PairWalkOutput {
    let mut essential = Vec::new();
    let mut pairing = Vec::new();
    walk_node(
        before_tree.root_node(),
        before_src,
        after_tree.root_node(),
        after_src,
        strip_comments,
        &mut essential,
        &mut pairing,
    );

    essential.sort_by_key(|r: &(usize, usize)| r.0);
    PairWalkOutput {
        essential_ranges: merge_ranges(essential),
        pairing,
    }
}

/// Recursive node-pair walker. Records exactly one outcome per node pair:
/// either a single `Pairing` (fully-matched subtree) or an essential range
/// (shape mismatch), or a recursion into children (partial match).
fn walk_node(
    a: Node<'_>,
    a_src: &[u8],
    b: Node<'_>,
    b_src: &[u8],
    strip_comments: bool,
    essential: &mut Vec<(usize, usize)>,
    pairing: &mut Vec<Pairing>,
) {
    // Shape mismatch at this level — entire after-subtree is essential.
    if !shapes_match(a, a_src, b, b_src) {
        essential.push((b.start_byte(), b.end_byte()));
        return;
    }

    // String-like nodes (string, no-substitution template_string) are treated
    // as opaque leaves: `shapes_match` already verified canonical content
    // equality (quote-normalised), so we record a pairing and stop recursing
    // into the quote-char children.
    if is_string_like(a) {
        pairing.push(Pairing {
            after_range: (b.start_byte(), b.end_byte()),
            before_range: (a.start_byte(), a.end_byte()),
        });
        return;
    }

    // Same shape. Collect meaningful (non-trivia, non-comment-when-stripped)
    // children for both sides.
    let a_children = meaningful_children(a, strip_comments);
    let b_children = meaningful_children(b, strip_comments);

    // Leaf or transparent: no children to align. The shape match above is
    // sufficient — record the pairing and return.
    if a_children.is_empty() && b_children.is_empty() {
        pairing.push(Pairing {
            after_range: (b.start_byte(), b.end_byte()),
            before_range: (a.start_byte(), a.end_byte()),
        });
        return;
    }

    // Align child sequences using a two-phase strategy:
    //   Phase 1 — patience LCS over full content hashes: anchors identical
    //             subtrees to their counterparts across the edit.
    //   Phase 2 — structural fallback: in each gap between anchors, pair
    //             remaining same-kind children in order. This handles the
    //             common case where a node is "modified in place" (e.g., a
    //             renamed identifier): its before and after versions hash
    //             differently, so patience LCS can't anchor them, but they
    //             ARE the counterparts and should be recursed into.
    let node_pairs = align_children(&a_children, a_src, &b_children, b_src);

    let mut all_matched = a_children.len() == b_children.len();
    let mut nested_essential = Vec::new();
    let mut nested_pairing = Vec::new();

    for pair in &node_pairs {
        match pair {
            NodePair::Match(ai, bi) => {
                walk_node(
                    a_children[*ai],
                    a_src,
                    b_children[*bi],
                    b_src,
                    strip_comments,
                    &mut nested_essential,
                    &mut nested_pairing,
                );
            }
            NodePair::InsertB(bi) => {
                let n = b_children[*bi];
                nested_essential.push((n.start_byte(), n.end_byte()));
                all_matched = false;
            }
            NodePair::DeleteA(_) => {
                all_matched = false;
            }
        }
    }

    // If every child paired off perfectly with no nested essential ranges and
    // no shape divergence within, record one pairing for the whole subtree.
    // Otherwise, propagate the nested results upwards.
    if all_matched && nested_essential.is_empty() {
        pairing.push(Pairing {
            after_range: (b.start_byte(), b.end_byte()),
            before_range: (a.start_byte(), a.end_byte()),
        });
        // Nested pairings from "all matched" subtrees are subsumed by this
        // outer pairing — drop them to keep the pairing list small.
        return;
    }

    essential.extend(nested_essential);
    pairing.extend(nested_pairing);
}

/// A pairing decision for two child slices. Like [`Pair`] but using child
/// slice indices directly.
enum NodePair {
    /// Both sides contributed a child at these indices.
    Match(usize, usize),
    /// Only the after (b) side has a child at this index.
    InsertB(usize),
    /// Only the before (a) side has a child at this index. The index is
    /// retained for symmetry with `InsertB` and potential future use (e.g.
    /// emitting deletion diagnostics).
    #[allow(dead_code)]
    DeleteA(usize),
}

/// Two-phase child alignment strategy.
///
/// Phase 1: patience LCS over full content hashes anchors identical subtrees.
///          Only `Match` pairs are used as anchors; DeleteA/InsertB outputs
///          from patience_align are discarded — they merely identify the gaps.
///
/// Phase 2: for each gap between consecutive anchors (and the leading /
///          trailing gaps), call [`pair_gap`] to structurally pair same-kind
///          children in order. This handles in-place modifications (e.g. a
///          renamed identifier or changed literal) where the before and after
///          nodes hash differently but are structurally counterparts.
fn align_children<'tree>(
    a_children: &[Node<'tree>],
    a_src: &[u8],
    b_children: &[Node<'tree>],
    b_src: &[u8],
) -> Vec<NodePair> {
    // Phase 1: extract Match anchors from patience LCS.
    let a_shapes: Vec<ContentShape> = a_children
        .iter()
        .map(|n| ContentShape::of(*n, a_src))
        .collect();
    let b_shapes: Vec<ContentShape> = b_children
        .iter()
        .map(|n| ContentShape::of(*n, b_src))
        .collect();
    let lcs_pairs = patience_align(&a_shapes, &b_shapes);

    // Collect only the Match anchors in order.
    let anchors: Vec<(usize, usize)> = lcs_pairs
        .iter()
        .filter_map(|p| {
            if let Pair::Match { a_index, b_index } = p {
                Some((*a_index, *b_index))
            } else {
                None
            }
        })
        .collect();

    // Phase 2: process each gap between anchors with structural fallback,
    // then emit the anchor Match itself.
    let mut result = Vec::new();
    let mut ai = 0usize;
    let mut bi = 0usize;

    for (a_anchor, b_anchor) in &anchors {
        // Gap before this anchor.
        pair_gap(
            a_children,
            ai,
            *a_anchor,
            b_children,
            bi,
            *b_anchor,
            &mut result,
        );
        result.push(NodePair::Match(*a_anchor, *b_anchor));
        ai = a_anchor + 1;
        bi = b_anchor + 1;
    }

    // Trailing gap after the last anchor.
    pair_gap(
        a_children,
        ai,
        a_children.len(),
        b_children,
        bi,
        b_children.len(),
        &mut result,
    );

    result
}

/// Pairs the gap `a_children[a_start..a_end]` with `b_children[b_start..b_end]`
/// using a structural (kind-based) order-preserving greedy match.
///
/// Two nodes are structurally paired if they share the same tree-sitter kind.
/// Within each kind group, pairing is 1:1 in order; excess nodes on either
/// side become DeleteA / InsertB.
///
/// This greedy left-to-right kind match handles the common "modified in place"
/// case (e.g., a renamed identifier: both sides have one `identifier` node, so
/// they pair up and walk_node recurses into them to find the specific diff).
fn pair_gap(
    a_children: &[Node<'_>],
    a_start: usize,
    a_end: usize,
    b_children: &[Node<'_>],
    b_start: usize,
    b_end: usize,
    result: &mut Vec<NodePair>,
) {
    let a_gap = &a_children[a_start..a_end];
    let b_gap = &b_children[b_start..b_end];

    if a_gap.is_empty() {
        for (offset, _) in b_gap.iter().enumerate() {
            result.push(NodePair::InsertB(b_start + offset));
        }
        return;
    }
    if b_gap.is_empty() {
        for (offset, _) in a_gap.iter().enumerate() {
            result.push(NodePair::DeleteA(a_start + offset));
        }
        return;
    }

    // Greedy left-to-right kind-based matching.
    let mut ai = 0usize;
    let mut bi = 0usize;
    while ai < a_gap.len() && bi < b_gap.len() {
        let a_kind = a_gap[ai].kind();
        let b_kind = b_gap[bi].kind();
        if a_kind == b_kind {
            result.push(NodePair::Match(a_start + ai, b_start + bi));
            ai += 1;
            bi += 1;
        } else {
            // Kinds differ: look ahead to see if we can find a matching kind.
            // Check if b_kind appears later in a_gap (skip forward in a first),
            // or a_kind appears later in b_gap (skip forward in b first).
            let a_has_b_kind = a_gap[ai..].iter().any(|n| n.kind() == b_kind);
            let b_has_a_kind = b_gap[bi..].iter().any(|n| n.kind() == a_kind);

            if !a_has_b_kind && !b_has_a_kind {
                // Neither side will ever match the other: emit both as Delete/Insert.
                result.push(NodePair::DeleteA(a_start + ai));
                result.push(NodePair::InsertB(b_start + bi));
                ai += 1;
                bi += 1;
            } else if b_has_a_kind && !a_has_b_kind {
                // a_kind appears later in b: advance b to find it.
                result.push(NodePair::InsertB(b_start + bi));
                bi += 1;
            } else {
                // b_kind appears later in a (or both): advance a.
                result.push(NodePair::DeleteA(a_start + ai));
                ai += 1;
            }
        }
    }
    // Drain remaining.
    while ai < a_gap.len() {
        result.push(NodePair::DeleteA(a_start + ai));
        ai += 1;
    }
    while bi < b_gap.len() {
        result.push(NodePair::InsertB(b_start + bi));
        bi += 1;
    }
}

/// Returns `true` for node kinds that are treated as opaque leaves by the
/// pair-walk: `string` and `template_string` (without substitutions). These
/// are branch nodes in the tree-sitter grammar but semantically atomic string
/// literals — recursing into their quote-char children is incorrect because
/// quote style is not meaningful.
fn is_string_like(node: Node<'_>) -> bool {
    match node.kind() {
        "string" => true,
        "template_string" => !crate::canonical::has_template_substitution(node),
        _ => false,
    }
}

/// Returns true if both nodes have the same canonical shape — same kind, and
/// for leaves, the same canonical leaf value (computed via the same rules as
/// [`crate::canonical`]).
///
/// For `string` and `template_string` (no substitution) branch nodes, the
/// canonical content (via [`crate::canonical::collect_string_content`]) is
/// compared instead of the raw bytes, normalising quote style.
fn shapes_match(a: Node<'_>, a_src: &[u8], b: Node<'_>, b_src: &[u8]) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    match a.kind() {
        "string" => {
            crate::canonical::collect_string_content(a, a_src)
                == crate::canonical::collect_string_content(b, b_src)
        }
        "template_string" => {
            let a_has_sub = crate::canonical::has_template_substitution(a);
            let b_has_sub = crate::canonical::has_template_substitution(b);
            if a_has_sub != b_has_sub {
                return false;
            }
            if !a_has_sub {
                crate::canonical::collect_string_content(a, a_src)
                    == crate::canonical::collect_string_content(b, b_src)
            } else {
                true // both have substitutions; recurse into children
            }
        }
        _ if a.child_count() == 0 && b.child_count() == 0 => {
            canonical_leaf(a, a_src) == canonical_leaf(b, b_src)
        }
        _ => true,
    }
}

/// Canonical leaf value used by `shapes_match` for leaf comparison. Mirrors
/// the rules in [`crate::canonical::emit_leaf`] — quote-stripping for strings,
/// numeric-separator removal for numbers, raw bytes otherwise.
///
/// In the tree-sitter TypeScript grammar `"string"` and `"template_string"`
/// are branch nodes (child_count > 0), so the arms for those kinds below are
/// defensive: they fire only if a grammar version ever promotes them to leaf
/// nodes. `shapes_match` already special-cases string-like branch nodes before
/// calling `canonical_leaf`, so these arms are safety nets rather than the
/// primary code path.
fn canonical_leaf(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    match node.kind() {
        // Defensive: if the grammar ever makes `string` a leaf, strip quotes.
        "string" => crate::canonical::strip_string_quotes(node, source),
        // Defensive: if the grammar ever makes `template_string` a leaf,
        // strip backticks (provided there are no substitutions).
        "template_string" if !crate::canonical::has_template_substitution(node) => {
            crate::canonical::strip_template_backticks(node, source)
        }
        "number" => crate::canonical::canonicalise_number(bytes),
        // Semicolons are trivia — treated as equal to "no semicolon" (ASI).
        ";" => Vec::new(),
        _ => bytes.to_vec(),
    }
}

/// Filters out trivia, separators, and (when requested) comment nodes from
/// a node's children. Drops:
///
/// - zero-width nodes (defensive; tree-sitter rarely exposes these)
/// - `;` (statement terminators — equivalent to ASI)
/// - `,` (list separators — trailing-comma equivalence)
/// - comments, when `strip_comments` is set
///
/// Transparent wrappers (parenthesized_expression, single-param
/// formal_parameters) are not skipped here — shape-match-with-recursion
/// handles them naturally, and a `(x)` expression already has identical kind
/// on both sides as long as both have parens. Mismatched paren usage between
/// before and after will produce an essential range covering the whole
/// expression. v2 should add explicit transparent-wrapper handling to keep
/// the essential range tight.
fn meaningful_children(node: Node<'_>, strip_comments: bool) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|c| {
            if c.start_byte() == c.end_byte() {
                return false;
            }
            if matches!(c.kind(), ";" | ",") {
                return false;
            }
            if strip_comments && matches!(c.kind(), "comment" | "html_comment") {
                return false;
            }
            true
        })
        .collect()
}

/// Full-content shape hash for patience LCS anchoring. Two nodes with the same
/// `ContentShape` have byte-for-byte identical canonical forms. Used in Phase 1
/// of [`align_children`] to pin identical subtrees.
///
/// Quote-style normalisation is applied for `string` / `template_string` nodes
/// via [`crate::canonical::collect_string_content`].
#[derive(Clone, Copy, PartialEq, Eq)]
struct ContentShape(u64);

impl ContentShape {
    fn of(node: Node<'_>, source: &[u8]) -> Self {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;
        let mut h = DefaultHasher::new();
        hash_node(node, source, &mut h);
        ContentShape(h.finish())
    }
}

/// Recursively hashes a node's canonical form into the given hasher.
///
/// Special cases for `string` and `template_string` (without substitutions):
/// instead of recursing into the quote-char children (which differ between
/// `'foo'` and `"foo"`), we hash only the canonical string content using
/// [`crate::canonical::collect_string_content`]. This makes quote-only changes
/// produce the same content hash, matching the canonical-view behaviour.
fn hash_node<H: std::hash::Hasher>(node: Node<'_>, source: &[u8], h: &mut H) {
    h.write(node.kind().as_bytes());
    h.write_u8(0);

    // String and template_string (without interpolation) are special: hash
    // their canonical content bytes so quote style doesn't affect the shape.
    if node.kind() == "string" {
        let content = crate::canonical::collect_string_content(node, source);
        h.write(b"string_content:");
        h.write(&content);
        h.write_u8(0);
        return;
    }
    if node.kind() == "template_string" && !crate::canonical::has_template_substitution(node) {
        let content = crate::canonical::collect_string_content(node, source);
        h.write(b"string_content:");
        h.write(&content);
        h.write_u8(0);
        return;
    }

    if node.child_count() == 0 {
        let leaf = canonical_leaf(node, source);
        h.write(&leaf);
        h.write_u8(0);
    } else {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.start_byte() == child.end_byte() {
                continue;
            }
            if matches!(child.kind(), ";" | ",") {
                continue;
            }
            hash_node(child, source, h);
        }
    }
}

fn merge_ranges(mut input: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if input.is_empty() {
        return input;
    }
    input.sort_by_key(|r| r.0);
    let mut out = Vec::with_capacity(input.len());
    let mut current = input[0];
    for r in input.into_iter().skip(1) {
        if r.0 <= current.1 {
            current.1 = current.1.max(r.1);
        } else {
            out.push(current);
            current = r;
        }
    }
    out.push(current);
    out
}
