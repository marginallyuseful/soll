//! `d` moves its edge from the instance of `a` with peer `b` to the instance
//! with peer `c`. No cycle. The diff must report `d` next to an unrelated change.

use std::collections::HashSet;

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::diff::diff_lockfiles;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;

fn diff(old: &str, new: &str) -> HashSet<String> {
    let hashes = |c: &str| compute_composite_hashes(&PnpmLockfileParser.parse(c).unwrap());
    diff_lockfiles(&hashes(old), &hashes(new))
}

/// Instance keys with the peer suffix in `packages:`.
fn in_packages(target: &str, other: &str, c_integrity: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  a@1.0.0(b@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      b: 1.0.0\n  a@1.0.0(c@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      c: 1.0.0\n  b@1.0.0:\n    resolution: {{integrity: sha512-ba==}}\n  c@1.0.0:\n    resolution: {{integrity: sha512-{c_integrity}==}}\n  d@1.0.0:\n    resolution: {{integrity: sha512-da==}}\n    dependencies:\n      a: {target}\n  other@1.0.0:\n    resolution: {{integrity: sha512-{other}==}}\n"
    )
}

/// Real lockfileVersion 9 form: one `packages:` entry, peer instances in `snapshots:`.
fn in_snapshots(target: &str, other: &str, c_integrity: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  a@1.0.0:\n    resolution: {{integrity: sha512-aba==}}\n  b@1.0.0:\n    resolution: {{integrity: sha512-ba==}}\n  c@1.0.0:\n    resolution: {{integrity: sha512-{c_integrity}==}}\n  d@1.0.0:\n    resolution: {{integrity: sha512-da==}}\n  other@1.0.0:\n    resolution: {{integrity: sha512-{other}==}}\n\nsnapshots:\n  a@1.0.0(b@1.0.0):\n    dependencies:\n      b: 1.0.0\n  a@1.0.0(c@1.0.0):\n    dependencies:\n      c: 1.0.0\n  b@1.0.0: {{}}\n  c@1.0.0: {{}}\n  d@1.0.0:\n    dependencies:\n      a: {target}\n  other@1.0.0: {{}}\n"
    )
}

type Form = fn(&str, &str, &str) -> String;

const FORMS: [(&str, Form); 2] = [("packages", in_packages), ("snapshots", in_snapshots)];

#[test]
fn peer_edge_move_reports_the_dependent() {
    for (form, lock) in FORMS {
        let got = diff(
            &lock("1.0.0(b@1.0.0)", "oa", "ca"),
            &lock("1.0.0(c@1.0.0)", "ob", "ca"),
        );
        assert!(got.contains("other"), "{form}: {got:?}");
        assert!(got.contains("d"), "{form}: d moved to the peer c: {got:?}");
    }
}

#[test]
fn peer_edge_move_alone_reports_the_dependent() {
    for (form, lock) in FORMS {
        let got = diff(
            &lock("1.0.0(b@1.0.0)", "oa", "ca"),
            &lock("1.0.0(c@1.0.0)", "oa", "ca"),
        );
        assert!(got.contains("d"), "{form}: {got:?}");
    }
}

/// An unknown suffix keeps the match by version: both instances count.
#[test]
fn unknown_suffix_keeps_the_match_by_version() {
    for (form, lock) in FORMS {
        let got = diff(
            &lock("1.0.0(zz@9.9.9)", "oa", "ca"),
            &lock("1.0.0(zz@9.9.9)", "oa", "cb"),
        );
        assert!(got.contains("d"), "{form}: {got:?}");
    }
}

/// An unknown version keeps all instances of the name.
#[test]
fn unknown_version_keeps_all_instances() {
    for (form, lock) in FORMS {
        let got = diff(
            &lock("9.9.9(zz@9.9.9)", "oa", "ca"),
            &lock("9.9.9(zz@9.9.9)", "oa", "cb"),
        );
        assert!(got.contains("d"), "{form}: {got:?}");
    }
}

/// A dependency value that is no string parses and drops the edge, as before.
#[test]
fn non_string_version_still_parses() {
    for (form, lock) in FORMS {
        let got = diff(&lock("1", "oa", "ca"), &lock("1", "oa", "cb"));
        assert!(got.contains("c") && got.contains("a"), "{form}: {got:?}");
    }
}

/// Real lockfileVersion 6 form: `d` lists `a` in `dependencies` with the peer
/// suffix and in `peerDependencies` with a range.
fn v6_declared_peer(target: &str, other: &str) -> String {
    format!(
        "lockfileVersion: '6.0'\npackages:\n  /a@1.0.0(b@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      b: 1.0.0\n  /a@1.0.0(c@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      c: 1.0.0\n  /b@1.0.0:\n    resolution: {{integrity: sha512-ba==}}\n  /c@1.0.0:\n    resolution: {{integrity: sha512-ca==}}\n  /d@1.0.0:\n    resolution: {{integrity: sha512-da==}}\n    dependencies:\n      a: {target}\n    peerDependencies:\n      a: ^1.0.0\n  /other@1.0.0:\n    resolution: {{integrity: sha512-{other}==}}\n"
    )
}

#[test]
fn peer_edge_move_with_declared_peer_reports_the_dependent_in_v6() {
    for other in ["ob", "oa"] {
        let got = diff(
            &v6_declared_peer("1.0.0(b@1.0.0)", "oa"),
            &v6_declared_peer("1.0.0(c@1.0.0)", other),
        );
        assert!(got.contains("d"), "other={other}: {got:?}");
    }
}
