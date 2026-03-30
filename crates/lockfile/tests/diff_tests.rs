//! Tests for lockfile diff: comparing composite hash maps.

use std::collections::HashMap;

use filescope_lockfile::diff::diff_lockfiles;
use filescope_lockfile::types::PackageCompositeHash;

fn hash(seed: &[u8]) -> PackageCompositeHash {
    PackageCompositeHash::from_bytes(seed)
}

#[test]
fn lockfile_diff_identical_lockfiles_empty_result() {
    // When old and new are identical, the diff must be empty.
    let mut old = HashMap::new();
    old.insert("lodash".to_string(), hash(b"lodash-hash"));
    old.insert("react".to_string(), hash(b"react-hash"));

    let new = old.clone();
    let changed = diff_lockfiles(&old, &new);
    assert!(
        changed.is_empty(),
        "identical lockfiles must produce empty diff"
    );
}

#[test]
fn lockfile_diff_package_added() {
    // A package present in new but not old is in the diff.
    let old = HashMap::new();
    let mut new = HashMap::new();
    new.insert("lodash".to_string(), hash(b"lodash-hash"));

    let changed = diff_lockfiles(&old, &new);
    assert!(changed.contains("lodash"), "added package must be in diff");
    assert_eq!(changed.len(), 1);
}

#[test]
fn lockfile_diff_package_removed() {
    // A package present in old but not new is in the diff.
    let mut old = HashMap::new();
    old.insert("lodash".to_string(), hash(b"lodash-hash"));
    let new = HashMap::new();

    let changed = diff_lockfiles(&old, &new);
    assert!(
        changed.contains("lodash"),
        "removed package must be in diff"
    );
    assert_eq!(changed.len(), 1);
}

#[test]
fn lockfile_diff_package_version_changed() {
    // A package with a different composite hash is in the diff.
    let mut old = HashMap::new();
    old.insert("lodash".to_string(), hash(b"lodash-old"));

    let mut new = HashMap::new();
    new.insert("lodash".to_string(), hash(b"lodash-new"));

    let changed = diff_lockfiles(&old, &new);
    assert!(
        changed.contains("lodash"),
        "changed package must be in diff"
    );
    assert_eq!(changed.len(), 1);
}

#[test]
fn lockfile_diff_unchanged_packages_not_in_result() {
    // Only changed packages are included; unchanged packages are excluded.
    let mut old = HashMap::new();
    old.insert("lodash".to_string(), hash(b"lodash-unchanged"));
    old.insert("react".to_string(), hash(b"react-old"));

    let mut new = HashMap::new();
    new.insert("lodash".to_string(), hash(b"lodash-unchanged"));
    new.insert("react".to_string(), hash(b"react-new"));

    let changed = diff_lockfiles(&old, &new);
    assert!(
        !changed.contains("lodash"),
        "unchanged lodash must not be in diff"
    );
    assert!(changed.contains("react"), "changed react must be in diff");
    assert_eq!(changed.len(), 1);
}

#[test]
fn lockfile_diff_multiple_changes() {
    // Multiple added/removed/changed packages all appear in the diff.
    let mut old = HashMap::new();
    old.insert("a".to_string(), hash(b"a-old"));
    old.insert("b".to_string(), hash(b"b-unchanged"));
    old.insert("c".to_string(), hash(b"c-to-remove"));

    let mut new = HashMap::new();
    new.insert("a".to_string(), hash(b"a-new"));
    new.insert("b".to_string(), hash(b"b-unchanged"));
    new.insert("d".to_string(), hash(b"d-added"));

    let changed = diff_lockfiles(&old, &new);
    assert!(changed.contains("a"), "modified a must be in diff");
    assert!(!changed.contains("b"), "unchanged b must not be in diff");
    assert!(changed.contains("c"), "removed c must be in diff");
    assert!(changed.contains("d"), "added d must be in diff");
    assert_eq!(changed.len(), 3);
}

#[test]
fn lockfile_diff_both_empty() {
    let old: HashMap<String, PackageCompositeHash> = HashMap::new();
    let new: HashMap<String, PackageCompositeHash> = HashMap::new();
    let changed = diff_lockfiles(&old, &new);
    assert!(changed.is_empty(), "both empty must produce empty diff");
}
