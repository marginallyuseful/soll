use std::collections::HashSet;
use std::path::{Path, PathBuf};

use soll_lockfile::manifest::{resolve_manifest_changes, DeoptScope, ManifestResolution};

fn set(items: &[&str]) -> HashSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn lock(foo_bar: &str, qux_integrity: &str, extra_snapshots: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\npackages:\n  bar@1.0.0:\n    resolution: {{integrity: sha512-bar1==}}\n  bar@2.0.0:\n    resolution: {{integrity: sha512-bar2==}}\n  foo@1.0.0:\n    resolution: {{integrity: sha512-foo1==}}\n  parent@1.0.0:\n    resolution: {{integrity: sha512-par1==}}\n  qux@1.0.0:\n    resolution: {{integrity: sha512-{qux_integrity}==}}\n\nsnapshots:\n  bar@1.0.0: {{}}\n  bar@2.0.0: {{}}\n  foo@1.0.0:\n    dependencies:\n      bar: {foo_bar}\n  parent@1.0.0:\n    dependencies:\n      foo: 1.0.0\n  qux@1.0.0: {{}}\n{extra_snapshots}"
    )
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

#[test]
fn snapshot_dependency_change_with_another_package_names_the_parents() {
    let old = lock("1.0.0", "qux1", "");
    let new = lock("2.0.0", "qux2", "");
    let resolution = resolve(&old, &new);
    assert_eq!(resolution.changed_packages, set(&["foo", "parent", "qux"]));
    assert!(resolution.deopts.is_empty());
}

#[test]
fn snapshot_dependency_change_alone_keeps_workspace_deopt() {
    let old = lock("1.0.0", "qux1", "");
    let new = lock("2.0.0", "qux1", "");
    let resolution = resolve(&old, &new);
    assert!(resolution.changed_packages.is_empty());
    assert_eq!(resolution.deopts.len(), 1);
    assert_eq!(resolution.deopts[0].scope, DeoptScope::Workspace);
}

#[test]
fn snapshot_peer_suffix_instance_change_with_another_package_names_the_package() {
    let old = lock(
        "1.0.0",
        "qux1",
        "  foo@1.0.0(bar@1.0.0):\n    dependencies:\n      bar: 1.0.0\n",
    );
    let new = lock(
        "1.0.0",
        "qux2",
        "  foo@1.0.0(bar@1.0.0):\n    dependencies:\n      bar: 2.0.0\n",
    );
    let resolution = resolve(&old, &new);
    assert_eq!(resolution.changed_packages, set(&["foo", "parent", "qux"]));
}

#[test]
fn name_of_main_stays_with_snapshots() {
    let old = lock("1.0.0", "qux1", "");
    let new = lock("1.0.0", "qux2", "");
    let resolution = resolve(&old, &new);
    assert_eq!(resolution.changed_packages, set(&["qux"]));
    assert!(resolution.deopts.is_empty());
}
