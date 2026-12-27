use std::collections::HashSet;
use std::path::{Path, PathBuf};

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::manifest::resolve_manifest_changes;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;

fn names(old: &str, new: &str) -> HashSet<String> {
    let parser = PnpmLockfileParser;
    let old = compute_composite_hashes(&parser.parse(old).unwrap());
    let new = compute_composite_hashes(&parser.parse(new).unwrap());
    diff_lockfiles(&old, &new)
}

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn v9(entries: &[(&str, &str)]) -> String {
    let mut out = "lockfileVersion: '9.0'\npackages:\n".to_string();
    for (key, integrity) in entries {
        out.push_str(&format!(
            "  {key}:\n    resolution: {{integrity: sha512-{integrity}==}}\n"
        ));
    }
    out
}

fn v6(entries: &[(&str, &str, &str)]) -> String {
    let mut out = "lockfileVersion: '6.0'\npackages:\n".to_string();
    for (key, integrity, deps) in entries {
        out.push_str(&format!(
            "  {key}:\n    resolution: {{integrity: sha512-{integrity}==}}\n{deps}"
        ));
    }
    out
}

#[test]
fn pnpm_first_of_two_versions_changes_with_another_package() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@1.0.0", "a2"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c2")]);
    assert_eq!(names(&old, &new), set(&["foo", "bar"]));
}

#[test]
fn pnpm_first_of_two_versions_changes_through_manifest_resolution() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@1.0.0", "a2"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c2")]);
    let read_base = |_: &Path| Some(old.clone());
    let read_current = |_: &Path| Some(new.clone());
    let resolution = resolve_manifest_changes(
        &[PathBuf::from("pnpm-lock.yaml")],
        &read_base,
        &read_current,
    );
    assert_eq!(resolution.changed_packages, set(&["foo", "bar"]));
}

#[test]
fn pnpm_removed_version_of_two_changes_with_another_package() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@2.0.0", "b"), ("bar@1.0.0", "c2")]);
    assert_eq!(names(&old, &new), set(&["foo", "bar"]));
}

#[test]
fn pnpm_added_version_changes_with_another_package() {
    let old = v9(&[("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c2")]);
    assert_eq!(names(&old, &new), set(&["foo", "bar"]));
}

#[test]
fn pnpm_unchanged_versions_give_no_change() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@2.0.0", "b"), ("bar@1.0.0", "c"), ("foo@1.0.0", "a")]);
    assert!(names(&old, &new).is_empty());
}

#[test]
fn pnpm_v6_peer_suffix_instances_of_one_version_both_count() {
    let old = v6(&[
        ("/foo@1.0.0(react@17.0.0)", "a", ""),
        ("/foo@1.0.0(react@18.0.0)", "a", ""),
        ("/bar@1.0.0", "c", ""),
    ]);
    let new = v6(&[
        ("/foo@1.0.0(react@17.0.0)", "a2", ""),
        ("/foo@1.0.0(react@18.0.0)", "a", ""),
        ("/bar@1.0.0", "c2", ""),
    ]);
    assert_eq!(names(&old, &new), set(&["foo", "bar"]));
}

#[test]
fn pnpm_v6_parent_of_dropped_version_is_changed_with_its_child() {
    let dep1 = "    dependencies:\n      foo: 1.0.0\n";
    let dep2 = "    dependencies:\n      foo: 2.0.0\n";
    let old = v6(&[
        ("/foo@1.0.0", "a", ""),
        ("/foo@2.0.0", "b", ""),
        ("/parent1@1.0.0", "p1", dep1),
        ("/parent2@1.0.0", "p2", dep2),
        ("/bar@1.0.0", "c", ""),
    ]);
    let new = v6(&[
        ("/foo@1.0.0", "a2", ""),
        ("/foo@2.0.0", "b", ""),
        ("/parent1@1.0.0", "p1", dep1),
        ("/parent2@1.0.0", "p2", dep2),
        ("/bar@1.0.0", "c2", ""),
    ]);
    assert_eq!(names(&old, &new), set(&["foo", "parent1", "bar"]));
}
