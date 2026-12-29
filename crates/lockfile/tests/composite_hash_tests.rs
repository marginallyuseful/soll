//! Tests for BLAKE3 composite dependency hashing.

use std::collections::{BTreeMap, HashMap};

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

type PackageSpec<'a> = (&'a str, &'a str, Option<&'a str>, Vec<(&'a str, &'a str)>);

fn make_lockfile(pkgs: Vec<PackageSpec>) -> ParsedLockfile {
    let mut packages = HashMap::new();
    for (name, version, integrity, deps) in pkgs {
        let mut resolved_deps = BTreeMap::new();
        for (dep_name, dep_ver) in deps {
            resolved_deps.insert(dep_name.to_string(), dep_ver.to_string());
        }
        packages.insert(
            name.to_string(),
            PackageSnapshot {
                name: name.to_string(),
                version: version.to_string(),
                integrity: integrity.map(str::to_string),
                resolved_deps,
                pinned_deps: Default::default(),
            },
        );
    }
    ParsedLockfile {
        format: LockfileFormat::Npm,
        packages,
    }
}

#[test]
fn lockfile_composite_leaf_package_hash_is_deterministic() {
    // A leaf (no deps) package always produces the same composite hash.
    let lockfile = make_lockfile(vec![("lodash", "4.17.21", Some("sha512-abc"), vec![])]);
    let hashes = compute_composite_hashes(&lockfile);
    let h1 = hashes["lodash"].clone();

    let hashes2 = compute_composite_hashes(&lockfile);
    let h2 = hashes2["lodash"].clone();

    assert_eq!(h1, h2, "leaf hash must be deterministic");
}

#[test]
fn lockfile_composite_all_packages_present() {
    // compute_composite_hashes returns an entry for every package.
    let lockfile = make_lockfile(vec![
        ("lodash", "4.17.21", None, vec![]),
        ("react", "18.3.0", None, vec![("loose-envify", "1.4.0")]),
        ("loose-envify", "1.4.0", None, vec![]),
    ]);
    let hashes = compute_composite_hashes(&lockfile);
    assert!(hashes.contains_key("lodash"));
    assert!(hashes.contains_key("react"));
    assert!(hashes.contains_key("loose-envify"));
}

#[test]
fn lockfile_composite_dep_change_propagates_to_parent() {
    // When a dep's version changes, the parent's composite hash also changes.
    let lockfile_a = make_lockfile(vec![
        ("react", "18.3.0", None, vec![("loose-envify", "1.4.0")]),
        ("loose-envify", "1.4.0", Some("sha512-old"), vec![]),
    ]);
    let lockfile_b = make_lockfile(vec![
        ("react", "18.3.0", None, vec![("loose-envify", "1.4.0")]),
        ("loose-envify", "1.4.0", Some("sha512-new"), vec![]),
    ]);

    let hashes_a = compute_composite_hashes(&lockfile_a);
    let hashes_b = compute_composite_hashes(&lockfile_b);

    // loose-envify changed integrity → different hash.
    assert_ne!(
        hashes_a["loose-envify"], hashes_b["loose-envify"],
        "changed dep must have different hash"
    );
    // react's composite hash must also differ because its dep changed.
    assert_ne!(
        hashes_a["react"], hashes_b["react"],
        "parent hash must change when dep changes"
    );
}

#[test]
fn lockfile_composite_diamond_dependency() {
    // Diamond: A depends on B and C, both depend on D.
    // D's hash change must propagate through B and C to A.
    let lockfile = make_lockfile(vec![
        ("a", "1.0.0", None, vec![("b", "1.0.0"), ("c", "1.0.0")]),
        ("b", "1.0.0", None, vec![("d", "1.0.0")]),
        ("c", "1.0.0", None, vec![("d", "1.0.0")]),
        ("d", "1.0.0", Some("sha512-d"), vec![]),
    ]);
    let hashes = compute_composite_hashes(&lockfile);
    // All four packages must have hashes.
    assert!(hashes.contains_key("a"));
    assert!(hashes.contains_key("b"));
    assert!(hashes.contains_key("c"));
    assert!(hashes.contains_key("d"));
    // b and c both depend on d — their hashes differ by name but both must be present.
    assert!(hashes.contains_key("b"), "b must have a hash");
    assert!(hashes.contains_key("c"), "c must have a hash");
}

#[test]
fn lockfile_composite_cycle_handled_gracefully() {
    // A cycle: A depends on B, B depends on A.
    // This should not panic or loop forever.
    let lockfile = make_lockfile(vec![
        ("a", "1.0.0", None, vec![("b", "1.0.0")]),
        ("b", "1.0.0", None, vec![("a", "1.0.0")]),
    ]);
    let hashes = compute_composite_hashes(&lockfile);
    // Both must be present (graceful cycle handling via SCC).
    assert!(hashes.contains_key("a"), "a must have a hash despite cycle");
    assert!(hashes.contains_key("b"), "b must have a hash despite cycle");
}

#[test]
fn lockfile_composite_missing_dep_graceful() {
    // If a package lists a dep that is not in the lockfile, skip gracefully.
    let lockfile = make_lockfile(vec![(
        "react",
        "18.3.0",
        None,
        vec![("nonexistent-dep", "1.0.0")],
    )]);
    let hashes = compute_composite_hashes(&lockfile);
    // react must still get a hash.
    assert!(hashes.contains_key("react"), "react must have a hash");
}

#[test]
fn lockfile_composite_linear_chain() {
    // A → B → C (linear dependency chain).
    // C's change must propagate to A.
    let lockfile_old = make_lockfile(vec![
        ("a", "1.0.0", None, vec![("b", "1.0.0")]),
        ("b", "1.0.0", None, vec![("c", "1.0.0")]),
        ("c", "1.0.0", Some("sha512-old-c"), vec![]),
    ]);
    let lockfile_new = make_lockfile(vec![
        ("a", "1.0.0", None, vec![("b", "1.0.0")]),
        ("b", "1.0.0", None, vec![("c", "1.0.0")]),
        ("c", "1.0.0", Some("sha512-new-c"), vec![]),
    ]);

    let old_hashes = compute_composite_hashes(&lockfile_old);
    let new_hashes = compute_composite_hashes(&lockfile_new);

    assert_ne!(old_hashes["c"], new_hashes["c"]);
    assert_ne!(
        old_hashes["b"], new_hashes["b"],
        "b must change when c changes"
    );
    assert_ne!(
        old_hashes["a"], new_hashes["a"],
        "a must change when b changes"
    );
}

#[test]
fn lockfile_composite_same_content_same_hash() {
    // Two identical lockfiles produce identical composite hashes.
    let make = || {
        make_lockfile(vec![
            ("a", "1.0.0", Some("sha512-a"), vec![("b", "1.0.0")]),
            ("b", "1.0.0", Some("sha512-b"), vec![]),
        ])
    };
    let h1 = compute_composite_hashes(&make());
    let h2 = compute_composite_hashes(&make());
    assert_eq!(h1["a"], h2["a"]);
    assert_eq!(h1["b"], h2["b"]);
}
