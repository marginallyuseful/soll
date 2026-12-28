use std::collections::HashSet;
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, DeoptScope, ManifestResolution};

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

fn resolve(old: &str, new: &str) -> ManifestResolution {
    let read_base = |_: &Path| Some(old.to_string());
    let read_current = |_: &Path| Some(new.to_string());
    resolve_manifest_changes(
        &[PathBuf::from("pnpm-lock.yaml")],
        &read_base,
        &read_current,
    )
}

fn assert_workspace_deopt(resolution: &ManifestResolution) {
    assert!(resolution.changed_packages.is_empty());
    assert_eq!(resolution.deopts.len(), 1);
    assert_eq!(
        resolution.deopts[0].reason,
        "lockfile changed but no package-level diff detected"
    );
    assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
}

#[test]
fn only_first_of_two_versions_changes_keeps_workspace_deopt() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b")]);
    let new = v9(&[("foo@1.0.0", "a2"), ("foo@2.0.0", "b")]);
    assert_workspace_deopt(&resolve(&old, &new));
}

#[test]
fn only_added_first_version_keeps_workspace_deopt() {
    let old = v9(&[("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    assert_workspace_deopt(&resolve(&old, &new));
}

#[test]
fn only_removed_first_version_keeps_workspace_deopt() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    let new = v9(&[("foo@2.0.0", "b"), ("bar@1.0.0", "c")]);
    assert_workspace_deopt(&resolve(&old, &new));
}

#[test]
fn reordered_keys_keep_the_name_that_main_reports() {
    let old = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b")]);
    let new = v9(&[("foo@2.0.0", "b"), ("foo@1.0.0", "a")]);
    let resolution = resolve(&old, &new);
    assert_eq!(resolution.changed_packages, set(&["foo"]));
    assert!(resolution.deopts.is_empty());
}

#[test]
fn name_of_main_stays_and_name_of_a_dropped_version_is_added() {
    let old = v9(&[
        ("baz@1.0.0", "x"),
        ("baz@2.0.0", "y"),
        ("foo@1.0.0", "a"),
        ("foo@2.0.0", "b"),
    ]);
    let new = v9(&[
        ("baz@1.0.0", "x2"),
        ("baz@2.0.0", "y"),
        ("foo@1.0.0", "a"),
        ("foo@2.0.0", "b2"),
    ]);
    let resolution = resolve(&old, &new);
    assert_eq!(resolution.changed_packages, set(&["foo", "baz"]));
    assert!(resolution.deopts.is_empty());
}

#[test]
fn byte_identical_lockfile_gives_neither_name_nor_deopt() {
    let lock = v9(&[("foo@1.0.0", "a"), ("foo@2.0.0", "b")]);
    let resolution = resolve(&lock, &lock);
    assert!(resolution.changed_packages.is_empty());
    assert!(resolution.deopts.is_empty());
}
