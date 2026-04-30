//! Patience-style longest common subsequence over slice indices.
//!
//! Used by the pair-walk to align variadic CST node lists (statement bodies,
//! named-import lists, struct-field lists). Patience LCS is preferred over
//! plain LCS because it favours unique-token anchors and produces alignments
//! that better preserve "outer structure" when an insertion / deletion happens
//! mid-list — the typical case for source-code edits.

/// Result of aligning two index sequences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pair {
    /// Index `a_index` in `a` matches index `b_index` in `b`.
    Match { a_index: usize, b_index: usize },
    /// Item at `b_index` in `b` was inserted (no counterpart in `a`).
    InsertB { b_index: usize },
    /// Item at `a_index` in `a` was deleted (no counterpart in `b`).
    DeleteA { a_index: usize },
}

/// Aligns two slices using Patience-style LCS over `Eq` items.
///
/// Returns a sequence of [`Pair`]s in input order: matches, insertions
/// (only-in-`b`), and deletions (only-in-`a`).
pub fn patience_align<T: Eq>(a: &[T], b: &[T]) -> Vec<Pair> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let unique_matches = unique_anchors(a, b);
    let lcs = patience_lcs(&unique_matches);

    interleave(a, b, &lcs)
}

/// Pairs of `(i, j)` where `a[i] == b[j]` and the value is unique within both
/// `a` and `b`. These act as anchors for patience LCS.
///
/// Complexity: O(n*m) where n = a.len(), m = b.len(). Acceptable for sibling
/// lists at typical CST node sizes (well under 100 children per node).
fn unique_anchors<T: Eq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let mut anchors = Vec::new();
    for (i, ai) in a.iter().enumerate() {
        let a_unique = a.iter().filter(|x| *x == ai).count() == 1;
        if !a_unique {
            continue;
        }
        let matches: Vec<_> = b.iter().enumerate().filter(|(_, bj)| *bj == ai).collect();
        if matches.len() == 1 {
            anchors.push((i, matches[0].0));
        }
    }
    anchors
}

/// Runs the patience LCS subroutine on a list of `(a_idx, b_idx)` anchors and
/// returns the longest increasing subsequence by `b_idx`.
fn patience_lcs(anchors: &[(usize, usize)]) -> Vec<(usize, usize)> {
    if anchors.is_empty() {
        return Vec::new();
    }
    // Sort anchors by a_idx (already in order from `unique_anchors`).
    // Find LIS on the b_idx column.
    let bs: Vec<usize> = anchors.iter().map(|(_, b)| *b).collect();
    let lis_indices = longest_increasing_subsequence(&bs);
    lis_indices.into_iter().map(|i| anchors[i]).collect()
}

/// Returns the indices (into `values`) that form a strictly-increasing
/// subsequence of maximum length, in order.
///
/// Complexity: O(n log n) via patience-stack + backpointer reconstruction.
/// `tails_index[k]` holds the index of the smallest tail among all
/// increasing subsequences of length `k + 1` seen so far. Reading
/// `tails_index[pos - 1]` after writing `tails_index[pos]` is safe because
/// the write only touches slot `pos`, so slot `pos - 1` still names the best
/// predecessor for the just-placed element.
fn longest_increasing_subsequence(values: &[usize]) -> Vec<usize> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let mut tails_index: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; n];

    for i in 0..n {
        let v = values[i];
        let pos = tails_index.partition_point(|&j| values[j] < v);
        if pos == tails_index.len() {
            tails_index.push(i);
        } else {
            tails_index[pos] = i;
        }
        prev[i] = if pos > 0 {
            Some(tails_index[pos - 1])
        } else {
            None
        };
    }

    let mut result = Vec::new();
    let mut current = tails_index.last().copied();
    while let Some(i) = current {
        result.push(i);
        current = prev[i];
    }
    result.reverse();
    result
}

/// Walks `matches` in order and emits a flat `Pair` sequence covering every
/// index in `a` and `b`: items between consecutive anchors (or before the
/// first / after the last) are emitted as `DeleteA` for `a` and `InsertB`
/// for `b`. Anchors themselves emit `Match`. Result preserves input order.
fn interleave<T: Eq>(a: &[T], b: &[T], matches: &[(usize, usize)]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut ai = 0usize;
    let mut bi = 0usize;
    let mut mi = 0usize;

    loop {
        if mi < matches.len() {
            let (a_anchor, b_anchor) = matches[mi];
            // Drain non-matched items in a up to this anchor.
            while ai < a_anchor {
                pairs.push(Pair::DeleteA { a_index: ai });
                ai += 1;
            }
            while bi < b_anchor {
                pairs.push(Pair::InsertB { b_index: bi });
                bi += 1;
            }
            pairs.push(Pair::Match {
                a_index: a_anchor,
                b_index: b_anchor,
            });
            ai = a_anchor + 1;
            bi = b_anchor + 1;
            mi += 1;
        } else {
            while ai < a.len() {
                pairs.push(Pair::DeleteA { a_index: ai });
                ai += 1;
            }
            while bi < b.len() {
                pairs.push(Pair::InsertB { b_index: bi });
                bi += 1;
            }
            break;
        }
    }
    pairs
}
