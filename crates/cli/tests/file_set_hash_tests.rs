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
