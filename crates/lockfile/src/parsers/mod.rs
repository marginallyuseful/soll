//! Format-specific lockfile parser adapters.
//!
//! Each sub-module implements [`crate::parser::LockfileParser`] for one lockfile
//! format. All adapters normalise their format's native structure into the common
//! [`crate::types::ParsedLockfile`] representation.

pub mod bun;
pub mod npm;
pub mod pnpm;
pub mod yarn_berry;
pub mod yarn_classic;

use std::collections::HashMap;

use crate::types::PackageSnapshot;

/// Keys packages by name when a name has one package and by instance key
/// when it has several, so no version of a shared name is dropped.
/// The first entry wins for a repeated instance key.
pub(crate) fn key_by_instance(
    instances: Vec<(String, PackageSnapshot)>,
) -> HashMap<String, PackageSnapshot> {
    let mut per_name: HashMap<String, usize> = HashMap::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut unique: Vec<(String, PackageSnapshot)> = Vec::new();
    for (instance_key, snapshot) in instances {
        if seen.insert(instance_key.clone()) {
            *per_name.entry(snapshot.name.clone()).or_default() += 1;
            unique.push((instance_key, snapshot));
        }
    }
    unique
        .into_iter()
        .map(|(instance_key, snapshot)| {
            let key = if per_name[&snapshot.name] > 1 {
                instance_key
            } else {
                snapshot.name.clone()
            };
            (key, snapshot)
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) enum Keying {
    Instance,
    NameFirst,
    NameLast,
}

pub(crate) fn key_packages(
    instances: Vec<(String, PackageSnapshot)>,
    keying: Keying,
) -> HashMap<String, PackageSnapshot> {
    match keying {
        Keying::Instance => key_by_instance(instances),
        Keying::NameFirst => {
            let mut packages = HashMap::new();
            for (_, snapshot) in instances {
                packages.entry(snapshot.name.clone()).or_insert(snapshot);
            }
            packages
        }
        Keying::NameLast => instances
            .into_iter()
            .map(|(_, snapshot)| (snapshot.name.clone(), snapshot))
            .collect(),
    }
}
