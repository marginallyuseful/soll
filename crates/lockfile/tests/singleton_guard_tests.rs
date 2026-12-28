//! A package outside any cycle must keep its composite hash. The block of
//! a component is written only for a component with more than one member.

use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;

const LOCK: &str = "lockfileVersion: '9.0'\npackages:\n  leaf@1.0.0:\n    resolution: {integrity: sha512-la==}\n  mid@2.0.0:\n    resolution: {integrity: sha512-mi==}\n    dependencies:\n      leaf: 1.0.0\n  top@3.0.0:\n    resolution: {integrity: sha512-to==}\n    dependencies:\n      mid: 2.0.0\n      leaf: 1.0.0\n  x@1.0.0:\n    resolution: {integrity: sha512-xa==}\n    dependencies:\n      y: 1.0.0\n      top: 3.0.0\n  y@1.0.0:\n    resolution: {integrity: sha512-ya==}\n    dependencies:\n      x: 1.0.0\n  user@1.0.0:\n    resolution: {integrity: sha512-us==}\n    dependencies:\n      x: 1.0.0\n";

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hashes of the packages outside the cycle, as computed on 9925289f.
#[test]
fn package_outside_a_cycle_keeps_its_hash() {
    let got = compute_composite_hashes(&PnpmLockfileParser.parse(LOCK).unwrap());
    let want = [
        (
            "leaf",
            "81dc417678905e67f727153becb7ca7e379f1089ac4b5e06c9dab20bac5a43c4",
        ),
        (
            "mid",
            "79bbcdee74f825621650229d4e79f993d6964fa6b3f78f9149094e69987f5f9e",
        ),
        (
            "top",
            "a2a2b330f09ab9c5e064f60be0a7eef36e2fe2560f1f7a30e67c778eece383ef",
        ),
    ];
    for (name, hash) in want {
        assert_eq!(hex(&got[name].0), hash, "{name}");
    }
}
