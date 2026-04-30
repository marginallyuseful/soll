//! Reconstructs the stripped output by walking the after-file byte-by-byte
//! and splicing in before bytes wherever a `Pairing` covers the position.
//!
//! `Pairing.after_range` and essential ranges are guaranteed disjoint by the
//! pair-walk in `crate::pair_walk`. Pairings are also non-overlapping with
//! one another (a parent's "all matched" decision absorbs its children's
//! pairings into a single record).

use crate::pair_walk::Pairing;

/// Reconstructs the stripped output.
pub fn reconstruct(
    before: &[u8],
    after: &[u8],
    essential_ranges: &[(usize, usize)],
    pairing: &[Pairing],
) -> Vec<u8> {
    let mut sorted_pairings: Vec<&Pairing> = pairing.iter().collect();
    sorted_pairings.sort_by_key(|p| p.after_range.0);

    let mut sorted_essential: Vec<(usize, usize)> = essential_ranges.to_vec();
    sorted_essential.sort_by_key(|r| r.0);

    let mut out = Vec::with_capacity(after.len());
    let mut pos = 0usize;
    let mut next_pairing = 0usize;
    let mut next_essential = 0usize;

    while pos < after.len() {
        // Pairing starts at this exact position?
        if next_pairing < sorted_pairings.len()
            && sorted_pairings[next_pairing].after_range.0 == pos
        {
            let p = sorted_pairings[next_pairing];
            out.extend_from_slice(&before[p.before_range.0..p.before_range.1]);
            pos = p.after_range.1;
            next_pairing += 1;
            // Skip over essential entries fully covered by this pairing — none
            // should exist by construction, but defensive code handles the case.
            while next_essential < sorted_essential.len()
                && sorted_essential[next_essential].1 <= pos
            {
                next_essential += 1;
            }
            continue;
        }
        // Essential range starts at this position?
        if next_essential < sorted_essential.len() && sorted_essential[next_essential].0 == pos {
            let r = sorted_essential[next_essential];
            out.extend_from_slice(&after[r.0..r.1]);
            pos = r.1;
            next_essential += 1;
            continue;
        }
        // No pairing or essential here: emit after byte verbatim. This covers
        // gaps between matched siblings (whitespace, separators) — see plan
        // notes for v1 limitations on gap handling.
        out.push(after[pos]);
        pos += 1;
    }
    out
}
