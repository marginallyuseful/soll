//! Tests for lockfile types: LockfileFormat, PackageSnapshot, ParsedLockfile, PackageCompositeHash.

use soll_lockfile::types::{LockfileFormat, PackageCompositeHash, PackageSnapshot, ParsedLockfile};
use std::collections::{BTreeMap, HashMap};

#[test]
fn lockfile_types_lockfile_format_variants() {
    // All five lockfile format variants must be constructible.
    let formats = [
        LockfileFormat::Npm,
        LockfileFormat::Pnpm,
        LockfileFormat::YarnClassic,
        LockfileFormat::YarnBerry,
        LockfileFormat::Bun,
    ];
    assert_eq!(formats.len(), 5);
}

#[test]
fn lockfile_types_lockfile_format_equality() {
    // LockfileFormat implements PartialEq.
    assert_eq!(LockfileFormat::Npm, LockfileFormat::Npm);
    assert_ne!(LockfileFormat::Npm, LockfileFormat::Pnpm);
}

#[test]
fn lockfile_types_package_snapshot_construction() {
    // PackageSnapshot can be constructed with all fields.
    let mut deps = BTreeMap::new();
    deps.insert("lodash".to_string(), "4.17.21".to_string());

    let snap = PackageSnapshot {
        name: "react".to_string(),
        version: "18.3.0".to_string(),
        integrity: Some("sha512-abc123".to_string()),
        resolved_deps: deps,
        pinned_deps: Default::default(),
    };

    assert_eq!(snap.name, "react");
    assert_eq!(snap.version, "18.3.0");
    assert_eq!(snap.integrity.as_deref(), Some("sha512-abc123"));
    assert_eq!(snap.resolved_deps["lodash"], "4.17.21");
}

#[test]
fn lockfile_types_package_snapshot_no_integrity() {
    // integrity is optional — can be None.
    let snap = PackageSnapshot {
        name: "pkg".to_string(),
        version: "1.0.0".to_string(),
        integrity: None,
        resolved_deps: BTreeMap::new(),
        pinned_deps: Default::default(),
    };
    assert!(snap.integrity.is_none());
}

#[test]
fn lockfile_types_package_snapshot_equality() {
    // Two PackageSnapshots with identical fields are equal.
    let a = PackageSnapshot {
        name: "a".to_string(),
        version: "1.0.0".to_string(),
        integrity: None,
        resolved_deps: BTreeMap::new(),
        pinned_deps: Default::default(),
    };
    let b = PackageSnapshot {
        name: "a".to_string(),
        version: "1.0.0".to_string(),
        integrity: None,
        resolved_deps: BTreeMap::new(),
        pinned_deps: Default::default(),
    };
    assert_eq!(a, b);
}

#[test]
fn lockfile_types_parsed_lockfile_construction() {
    // ParsedLockfile can be built from a format and a package map.
    let mut packages = HashMap::new();
    packages.insert(
        "lodash".to_string(),
        PackageSnapshot {
            name: "lodash".to_string(),
            version: "4.17.21".to_string(),
            integrity: None,
            resolved_deps: BTreeMap::new(),
            pinned_deps: Default::default(),
        },
    );

    let lockfile = ParsedLockfile {
        format: LockfileFormat::Npm,
        packages,
    };

    assert_eq!(lockfile.format, LockfileFormat::Npm);
    assert!(lockfile.packages.contains_key("lodash"));
    assert_eq!(lockfile.packages["lodash"].version, "4.17.21");
}

#[test]
fn lockfile_types_composite_hash_from_bytes() {
    // from_bytes produces a BLAKE3 hash of the input.
    let hash = PackageCompositeHash::from_bytes(b"hello world");
    // Hash must be 32 bytes — verify no panic and non-zero output.
    assert_ne!(hash.0, [0u8; 32]);
}

#[test]
fn lockfile_types_composite_hash_deterministic() {
    // Identical input produces identical hash.
    let h1 = PackageCompositeHash::from_bytes(b"deterministic");
    let h2 = PackageCompositeHash::from_bytes(b"deterministic");
    assert_eq!(h1, h2);
}

#[test]
fn lockfile_types_composite_hash_distinct_inputs() {
    // Different inputs produce different hashes.
    let h1 = PackageCompositeHash::from_bytes(b"input_a");
    let h2 = PackageCompositeHash::from_bytes(b"input_b");
    assert_ne!(h1, h2);
}

#[test]
fn lockfile_types_composite_hash_display() {
    // Display implementation produces a hex string of length 64.
    let hash = PackageCompositeHash::from_bytes(b"display test");
    let s = hash.to_string();
    assert_eq!(s.len(), 64, "hex display must be 64 chars");
    assert!(s.chars().all(|c| c.is_ascii_hexdigit()), "must be hex");
}

#[test]
fn lockfile_types_composite_hash_hashable() {
    // PackageCompositeHash can be used as a HashMap key.
    let mut map: HashMap<PackageCompositeHash, &str> = HashMap::new();
    let key = PackageCompositeHash::from_bytes(b"key");
    map.insert(key.clone(), "value");
    assert_eq!(map[&key], "value");
}
