//! Tests for byte-range emit.

use soll_strip::emit::reconstruct;
use soll_strip::pair_walk::Pairing;

#[test]
fn no_essential_ranges_returns_before_bytes() {
    let before = b"hello";
    let after = b"HELLO";
    let pairing = vec![Pairing {
        after_range: (0, 5),
        before_range: (0, 5),
    }];
    let out = reconstruct(before, after, &[], &pairing);
    assert_eq!(out, b"hello");
}

#[test]
fn fully_essential_returns_after_bytes() {
    let before = b"";
    let after = b"hello";
    let out = reconstruct(before, after, &[(0, 5)], &[]);
    assert_eq!(out, b"hello");
}

#[test]
fn mixed_emits_before_for_unchanged_after_for_essential() {
    // "hello world" -> "HELLO world"
    let before = b"hello world";
    let after = b"HELLO world";
    let pairing = vec![Pairing {
        after_range: (5, 11), // " world"
        before_range: (5, 11),
    }];
    let out = reconstruct(before, after, &[(0, 5)], &pairing);
    // Essential range (0,5) emits after bytes "HELLO". Then (5,11) is paired,
    // so we emit before bytes for that range, which is " world".
    assert_eq!(out, b"HELLO world");
}

#[test]
fn unpaired_unchanged_region_falls_back_to_after_bytes() {
    let before = b"";
    let after = b"new code";
    let out = reconstruct(before, after, &[], &[]);
    assert_eq!(out, b"new code");
}
