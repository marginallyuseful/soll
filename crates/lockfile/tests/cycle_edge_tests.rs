//! An edge inside a dependency cycle changes the resolved graph, so the
//! diff must report a member of the cycle. The cycle hash must feed each edge
//! between members.

use std::collections::HashSet;

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;
use soll_lockfile::types::PackageCompositeHash;

type Hashes = std::collections::HashMap<String, soll_lockfile::types::PackageCompositeHash>;

fn hashes(content: &str) -> Hashes {
    compute_composite_hashes(&PnpmLockfileParser.parse(content).unwrap())
}

fn diff(old: &str, new: &str) -> HashSet<String> {
    diff_lockfiles(&hashes(old), &hashes(new))
}

type Entry<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn lock(entries: &[Entry]) -> String {
    let mut out = "lockfileVersion: '9.0'\npackages:\n".to_string();
    for (key, integrity, deps) in entries {
        out.push_str(&format!(
            "  {key}:\n    resolution: {{integrity: sha512-{integrity}==}}\n"
        ));
        if !deps.is_empty() {
            out.push_str("    dependencies:\n");
            for (name, version) in *deps {
                out.push_str(&format!("      {name}: {version}\n"));
            }
        }
    }
    out
}

fn same_hash(h: &Hashes, keys: &[&str]) {
    for key in keys {
        assert_eq!(
            h[*key], h[keys[0]],
            "{key} is not in the cycle of {}",
            keys[0]
        );
    }
}

/// Cycle x -> y -> z -> x, with `z -> y` added when `edge` is set.
fn cycle(edge: bool, other: &str) -> String {
    let z: &[(&str, &str)] = if edge {
        &[("x", "1.0.0"), ("y", "1.0.0")]
    } else {
        &[("x", "1.0.0")]
    };
    lock(&[
        ("x@1.0.0", "xa", &[("y", "1.0.0"), ("lib", "1.0.0")]),
        ("y@1.0.0", "ya", &[("z", "1.0.0")]),
        ("z@1.0.0", "za", z),
        ("lib@1.0.0", "liba", &[]),
        ("other@1.0.0", other, &[]),
    ])
}

#[test]
fn cycle_edge_added_with_unrelated_change_reports_a_member() {
    let (old, new) = (cycle(false, "oa"), cycle(true, "ob"));
    same_hash(&hashes(&old), &["x", "y", "z"]);
    let got = diff(&old, &new);
    assert!(got.contains("other"), "{got:?}");
    assert!(
        got.contains("z"),
        "edge z -> y added inside the cycle: {got:?}"
    );
}

#[test]
fn cycle_edge_removed_with_unrelated_change_reports_a_member() {
    let (old, new) = (cycle(true, "oa"), cycle(false, "ob"));
    let got = diff(&old, &new);
    assert!(got.contains("other"), "{got:?}");
    assert!(
        got.contains("z"),
        "edge z -> y removed inside the cycle: {got:?}"
    );
}

/// Two versions of `a` in one cycle. `c -> a` moves from 1.0.0 to 2.0.0.
fn instances(c_uses: &str, other: &str) -> String {
    lock(&[
        ("a@1.0.0", "a1", &[("b", "1.0.0")]),
        ("a@2.0.0", "a2", &[("c", "1.0.0"), ("d", "1.0.0")]),
        ("b@1.0.0", "ba", &[("a", "2.0.0")]),
        ("c@1.0.0", "ca", &[("a", c_uses)]),
        ("d@1.0.0", "da", &[("a", "1.0.0")]),
        ("other@1.0.0", other, &[]),
    ])
}

#[test]
fn edge_moved_between_two_instances_in_a_cycle_reports_a_member() {
    let (old, new) = (instances("1.0.0", "oa"), instances("2.0.0", "ob"));
    let h = hashes(&old);
    same_hash(&h, &["b", "c", "d"]);
    let got = diff(&old, &new);
    assert!(got.contains("other"), "{got:?}");
    assert!(
        got.contains("c"),
        "c now imports a@2.0.0 instead of a@1.0.0: {got:?}"
    );
}

/// Cycle x <-> y with no outside dependency. Pins the byte rule of the
/// component hash.
#[test]
fn component_hash_input_follows_the_byte_rule() {
    let content = lock(&[
        ("x@1.0.0", "xa", &[("y", "1.0.0")]),
        ("y@1.0.0", "ya", &[("x", "1.0.0")]),
    ]);
    let mut want: Vec<u8> = Vec::new();
    for (key, version, integrity, dep) in [
        ("x", "1.0.0", "sha512-xa==", "y"),
        ("y", "1.0.0", "sha512-ya==", "x"),
    ] {
        want.extend_from_slice(format!("{key}\0{version}\0{integrity}\0").as_bytes());
        want.extend_from_slice(format!("scc\0{key}\0{dep}\0{dep}\0").as_bytes());
    }
    let got = hashes(&content);
    assert_eq!(got["x"], PackageCompositeHash::from_bytes(&want));
}
