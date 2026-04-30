//! Tests for Patience-style longest common subsequence on canonical nodes.

use soll_strip::lcs::{patience_align, Pair};

#[test]
fn identical_sequences_align_one_to_one() {
    let pairs = patience_align(&[1, 2, 3], &[1, 2, 3]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match {
                a_index: 0,
                b_index: 0
            },
            Pair::Match {
                a_index: 1,
                b_index: 1
            },
            Pair::Match {
                a_index: 2,
                b_index: 2
            },
        ]
    );
}

#[test]
fn insertion_in_middle_keeps_outer_alignment() {
    let pairs = patience_align(&[1, 2, 4], &[1, 2, 3, 4]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match {
                a_index: 0,
                b_index: 0
            },
            Pair::Match {
                a_index: 1,
                b_index: 1
            },
            Pair::InsertB { b_index: 2 },
            Pair::Match {
                a_index: 2,
                b_index: 3
            },
        ]
    );
}

#[test]
fn deletion_keeps_outer_alignment() {
    let pairs = patience_align(&[1, 2, 3, 4], &[1, 2, 4]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match {
                a_index: 0,
                b_index: 0
            },
            Pair::Match {
                a_index: 1,
                b_index: 1
            },
            Pair::DeleteA { a_index: 2 },
            Pair::Match {
                a_index: 3,
                b_index: 2
            },
        ]
    );
}

#[test]
fn fully_disjoint_sequences_have_no_matches() {
    let pairs = patience_align(&[1, 2, 3], &[4, 5, 6]);
    assert!(pairs.iter().all(|p| !matches!(p, Pair::Match { .. })));
}
