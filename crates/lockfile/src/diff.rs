//! Lockfile diff: compares two composite-hash maps and returns changed packages.

use std::collections::{HashMap, HashSet};

use crate::types::PackageCompositeHash;

/// Returns the set of package names whose composite hash changed between
/// two lockfile snapshots.
///
/// A package is included in the result if it was:
/// - **Added** — present in `new` but not `old`.
/// - **Removed** — present in `old` but not `new`.
/// - **Modified** — present in both but with a different composite hash.
///
/// Packages that are identical in both snapshots are excluded. An empty
/// result means the lockfiles are semantically equivalent.
pub fn diff_lockfiles(
    old: &HashMap<String, PackageCompositeHash>,
    new: &HashMap<String, PackageCompositeHash>,
) -> HashSet<String> {
    let mut changed = HashSet::new();

    // Packages removed or modified.
    for (name, old_hash) in old {
        match new.get(name) {
            Some(new_hash) if new_hash == old_hash => {
                // Unchanged — skip.
            }
            Some(_) => {
                // Modified.
                changed.insert(name.clone());
            }
            None => {
                // Removed.
                changed.insert(name.clone());
            }
        }
    }

    // Packages added (present in new but not old).
    for name in new.keys() {
        if !old.contains_key(name) {
            changed.insert(name.clone());
        }
    }

    changed
}
