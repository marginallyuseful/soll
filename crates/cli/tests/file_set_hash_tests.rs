use filescope_cli::file_set_hash::order_independent_hash;
use rustc_hash::FxHashSet;

#[test]
fn same_files_different_insertion_order_same_hash() {
    let a: FxHashSet<String> = ["x.ts", "y.ts", "z.ts"]
        .into_iter()
        .map(String::from)
        .collect();
    let b: FxHashSet<String> = ["z.ts", "x.ts", "y.ts"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn added_file_changes_hash() {
    let a: FxHashSet<String> = ["x.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    assert_ne!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn removed_file_changes_hash() {
    let a: FxHashSet<String> = ["x.ts", "y.ts"].into_iter().map(String::from).collect();
    let b: FxHashSet<String> = ["x.ts"].into_iter().map(String::from).collect();
    assert_ne!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn empty_set_produces_deterministic_hash() {
    let a: FxHashSet<String> = FxHashSet::default();
    let b: FxHashSet<String> = FxHashSet::default();
    assert_eq!(order_independent_hash(&a), order_independent_hash(&b));
}

#[test]
fn order_independent_hash_is_commutative() {
    // XOR is commutative: a ^ b == b ^ a
    // Verify that sets with the same elements in different nominal orders
    // all produce the same digest — which is the property relied on by
    // `resolution_invalidation_key` and `graph_invalidation_key`.
    let sets: Vec<FxHashSet<String>> = vec![
        ["a.ts", "b.ts", "c.ts", "d.ts", "e.ts"]
            .into_iter()
            .map(String::from)
            .collect(),
        ["e.ts", "d.ts", "c.ts", "b.ts", "a.ts"]
            .into_iter()
            .map(String::from)
            .collect(),
        ["c.ts", "a.ts", "e.ts", "b.ts", "d.ts"]
            .into_iter()
            .map(String::from)
            .collect(),
    ];
    let expected = order_independent_hash(&sets[0]);
    for s in &sets[1..] {
        assert_eq!(order_independent_hash(s), expected);
    }
}
