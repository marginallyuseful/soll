//! Yarn berry (v2+) `yarn.lock` parser (YAML format with `__metadata` key).
//!
//! Berry lockfiles are YAML. Each entry key is a quoted `"name@protocol:range"`
//! string. The `__metadata` top-level key distinguishes berry from yarn classic v1.

use std::collections::BTreeMap;

use serde_yaml::Value;

use super::{key_packages, Keying};
use crate::error::LockfileError;
use crate::parser::LockfileParser;
use crate::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

/// Parser adapter for Yarn berry (v2+) `yarn.lock` files.
///
/// Yarn berry uses a YAML-like format with `__metadata` at the top level.
/// The [`is_berry`] function probes for this key to distinguish berry from
/// Yarn v1 classic files.
pub struct YarnBerryParser;

impl LockfileParser for YarnBerryParser {
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::Instance)
    }

    fn parse_by_name(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::NameFirst)
    }
}

impl YarnBerryParser {
    /// Parses Yarn berry `yarn.lock` content.
    ///
    /// Parses the YAML structure, skips `__metadata`, and extracts package
    /// entries. `checksum` is captured as `integrity`. Dependencies and
    /// peer dependencies are merged into `resolved_deps`.
    fn parse_keyed(&self, content: &str, keying: Keying) -> Result<ParsedLockfile, LockfileError> {
        let mapping: serde_yaml::Mapping =
            serde_yaml::from_str(content).map_err(|e| LockfileError::Parse(e.to_string()))?;

        let mut instances = Vec::new();

        for (key, entry) in &mapping {
            let key_str = match key.as_str() {
                Some(s) => s,
                None => continue,
            };

            // Skip the __metadata entry — it's not a package.
            if key_str == "__metadata" {
                continue;
            }

            let entry_map = match entry.as_mapping() {
                Some(m) => m,
                None => continue,
            };

            let version = entry_map
                .get("version")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();

            // Berry uses `checksum` instead of registry `integrity`.
            let integrity = entry_map
                .get("checksum")
                .and_then(Value::as_str)
                .map(str::to_string);

            let resolved_deps = extract_berry_deps(entry_map);

            // Extract the canonical package name from the key.
            // Key format: `"name@protocol:range"` or `"name@protocol:range, name@protocol:range"`.
            // Use the first variant only.
            let first_key = key_str.split(", ").next().unwrap_or(key_str);
            let name = extract_berry_package_name(first_key.trim().trim_matches('"'));

            instances.push((
                format!("{name}@{version}"),
                PackageSnapshot {
                    name: name.to_string(),
                    version,
                    integrity,
                    resolved_deps,
                    pinned_deps: Default::default(),
                },
            ));
        }

        let packages = key_packages(instances, keying);

        Ok(ParsedLockfile {
            format: LockfileFormat::YarnBerry,
            packages,
        })
    }
}

/// Returns `true` if the `yarn.lock` content is in yarn berry (v2+) format.
///
/// Berry lockfiles contain a `__metadata:` key at the top level. Classic v1
/// files use a comment header but no `__metadata`. This check is deliberately
/// cheap (substring search) so that format dispatch stays O(1).
pub fn is_berry(content: &str) -> bool {
    content.contains("__metadata:")
}

/// Extracts the package name from a berry key like `"lodash@npm:^4.17.21"`.
///
/// Handles scoped packages: `"@scope/name@npm:^1.0.0"` → `@scope/name`.
/// Strips protocol prefix from version range (everything after `@npm:`, etc.).
fn extract_berry_package_name(key: &str) -> &str {
    if let Some(stripped) = key.strip_prefix('@') {
        // Scoped package: find the `@` that introduces the version/protocol.
        if let Some(at) = stripped.find('@') {
            return &key[..at + 1]; // Include leading `@`.
        }
        return key;
    }
    // Unscoped: find the first `@`.
    if let Some(at) = key.find('@') {
        return &key[..at];
    }
    key
}

/// Extracts `dependencies` and `peerDependencies` into a flat `BTreeMap`.
///
/// Berry dependency values use `"npm:^version"` format — we strip the
/// protocol prefix to store only the version range.
fn extract_berry_deps(map: &serde_yaml::Mapping) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();

    for key in &["dependencies", "peerDependencies"] {
        if let Some(Value::Mapping(deps)) = map.get(key) {
            for (dep_name, dep_ver) in deps {
                if let (Some(name), Some(ver)) = (dep_name.as_str(), dep_ver.as_str()) {
                    // Strip protocol prefix: `"npm:^1.0.0"` → `"^1.0.0"`.
                    let ver = ver
                        .find(':')
                        .map(|p| &ver[p + 1..])
                        .unwrap_or(ver)
                        .trim_matches('"');
                    result.insert(name.to_string(), ver.to_string());
                }
            }
        }
    }

    result
}
