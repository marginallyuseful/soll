//! pnpm `pnpm-lock.yaml` lockfile parser (lockfileVersion 6 and 9).
//!
//! v9: packages keyed by `name@version` (with optional peer suffix).
//! v6: packages keyed by `/name@version` (leading slash).
//! Workspace packages (resolution type: directory or link:) are filtered out.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_yaml::Value;

use super::{key_packages, Keying};
use crate::error::LockfileError;
use crate::parser::LockfileParser;
use crate::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

/// Parser adapter for pnpm `pnpm-lock.yaml` files.
///
/// A name with one package is keyed by the name. A name with several
/// packages is keyed by each full lockfile key, so no version is dropped.
///
/// Supports lockfileVersion 6 (keys like `/name@version`) and 9 (keys like
/// `name@version`). The peer suffix stays in the version of a dependency and in the key of an instance.
pub struct PnpmLockfileParser;

/// Top-level pnpm lockfile structure for serde_yaml deserialization.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct RawPnpmLockfile {
    lockfile_version: serde_yaml::Value,
    #[serde(default)]
    packages: serde_yaml::Mapping,
    #[serde(default)]
    snapshots: serde_yaml::Mapping,
}

impl LockfileParser for PnpmLockfileParser {
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::Instance)
    }

    fn parse_by_name(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::NameLast)
    }
}

impl PnpmLockfileParser {
    /// Parses `pnpm-lock.yaml` content.
    ///
    /// Handles both v6 (leading-slash keys) and v9 (`name@version` keys).
    /// Workspace packages are filtered by checking for directory/link resolution types.
    fn parse_keyed(&self, content: &str, keying: Keying) -> Result<ParsedLockfile, LockfileError> {
        let raw: RawPnpmLockfile =
            serde_yaml::from_str(content).map_err(|e| LockfileError::Parse(e.to_string()))?;

        let snapshot_deps = match keying {
            Keying::Instance => snapshot_dependencies(&raw.snapshots),
            _ => HashMap::new(),
        };
        let peers = peer_instances(&snapshot_deps);

        let mut instances: Vec<(String, PackageSnapshot)> = Vec::new();

        for (key, entry) in &raw.packages {
            let key_str = match key.as_str() {
                Some(s) => s,
                None => continue,
            };

            // Filter workspace packages: resolution.type == "directory" or link: protocol.
            if is_workspace_package(entry) {
                continue;
            }

            let (name, version) = parse_pnpm_key(key_str);

            let integrity = extract_integrity(entry);
            let own_deps = extract_deps(entry);
            let own_pins = extract_pins(entry);
            let instance_key = key_str.strip_prefix('/').unwrap_or(key_str).to_string();
            // Each peer instance in `snapshots:` is one instance. The bare
            // key stays an instance when it has a snapshot of its own.
            let peer_keys = peers.get(instance_key.as_str());
            let bare = snapshot_deps.get(&instance_key);
            let mut keys: Vec<&str> = Vec::new();
            if bare.is_some() || peer_keys.is_none() {
                keys.push(&instance_key);
            }
            keys.extend(peer_keys.into_iter().flatten().copied());

            for key in keys {
                let mut resolved_deps = own_deps.clone();
                if let Some(deps) = snapshot_deps.get(key) {
                    resolved_deps.extend(deps.clone());
                }
                instances.push((
                    key.to_string(),
                    PackageSnapshot {
                        name: name.to_string(),
                        version: version.to_string(),
                        integrity: integrity.clone(),
                        resolved_deps,
                        pinned_deps: own_pins.clone(),
                    },
                ));
            }
        }

        let packages = key_packages(instances, keying);

        Ok(ParsedLockfile {
            format: LockfileFormat::Pnpm,
            packages,
        })
    }
}

/// Parses a pnpm package key into `(name, version)`.
///
/// Handles three key formats:
/// - v6 leading slash: `/lodash@4.17.21` → `("lodash", "4.17.21")`
/// - v6 scoped: `/@scope/pkg@1.0.0` → `("@scope/pkg", "1.0.0")`
/// - v9: `lodash@4.17.21` → `("lodash", "4.17.21")`
/// - With peer suffix: `react@18.3.0(@types/react@18.3.0)` → `("react", "18.3.0")`
fn parse_pnpm_key(key: &str) -> (&str, &str) {
    // Strip leading slash (v6 format).
    let key = key.strip_prefix('/').unwrap_or(key);

    // Find the last `@` that separates name from version.
    // For scoped packages like `@scope/name@version`, we need the @ after the name.
    let version_at = if let Some(stripped) = key.strip_prefix('@') {
        // Scoped: skip the leading `@scope/name` part, then find the version `@`.
        stripped.find('@').map(|i| i + 1)
    } else {
        key.find('@')
    };

    let (name, version) = match version_at {
        Some(at_pos) => (&key[..at_pos], &key[at_pos + 1..]),
        None => (key, ""),
    };

    // Strip peer dependency suffix from version: `18.3.0(@types/react@18.3.0)` → `18.3.0`
    let version = version
        .find('(')
        .map(|pos| &version[..pos])
        .unwrap_or(version);

    (name, version)
}

/// Returns `true` if the package entry represents a workspace package.
///
/// Workspace packages are identified by `resolution.type == "directory"` or
/// `resolution.directory` field being present, or `link:` protocol in `resolved`.
fn is_workspace_package(entry: &Value) -> bool {
    if let Some(resolution) = entry.get("resolution") {
        if let Some(r#type) = resolution.get("type") {
            if r#type.as_str() == Some("directory") || r#type.as_str() == Some("link") {
                return true;
            }
        }
        // v6 style: resolution has `directory` field.
        if resolution.get("directory").is_some() {
            return true;
        }
    }
    false
}

/// Extracts the integrity hash from a package's `resolution` object.
fn extract_integrity(entry: &Value) -> Option<String> {
    entry
        .get("resolution")?
        .get("integrity")?
        .as_str()
        .map(str::to_string)
}

/// Extracts `dependencies` and `peerDependencies` into a flat `BTreeMap`.
///
/// For pnpm, peer deps may be encoded in the version key suffix but are
/// also sometimes listed under `peerDependencies`. We collect both.
fn extract_deps(entry: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();

    for key in &["dependencies", "peerDependencies", "optionalDependencies"] {
        if let Some(Value::Mapping(deps)) = entry.get(key) {
            for (dep_name, dep_ver) in deps {
                if let (Some(name), Some(ver)) = (dep_name.as_str(), dep_ver.as_str()) {
                    // The peer suffix names the instance that the edge targets.
                    map.insert(name.to_string(), ver.to_string());
                }
            }
        }
    }

    map
}

/// Versions with a peer suffix in `dependencies` and `optionalDependencies`.
/// A range in `peerDependencies` replaces them in `extract_deps`.
fn extract_pins(entry: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for key in &["dependencies", "optionalDependencies"] {
        if let Some(Value::Mapping(deps)) = entry.get(key) {
            for (name, ver) in deps {
                if let (Some(name), Some(ver)) = (name.as_str(), ver.as_str()) {
                    if ver.contains('(') {
                        map.insert(name.to_string(), ver.to_string());
                    }
                }
            }
        }
    }
    map
}

/// Dependencies of each snapshot, keyed by the full snapshot key.
fn snapshot_dependencies(
    snapshots: &serde_yaml::Mapping,
) -> HashMap<String, BTreeMap<String, String>> {
    snapshots
        .iter()
        .filter_map(|(key, entry)| Some((key.as_str()?.to_string(), extract_deps(entry))))
        .collect()
}

/// Snapshot keys of the peer instances of each package key, sorted.
fn peer_instances(
    snapshot_deps: &HashMap<String, BTreeMap<String, String>>,
) -> HashMap<&str, Vec<&str>> {
    let mut peers: HashMap<&str, Vec<&str>> = HashMap::new();
    for key in snapshot_deps.keys() {
        if let Some(pos) = key.find('(') {
            peers.entry(&key[..pos]).or_default().push(key);
        }
    }
    for list in peers.values_mut() {
        list.sort_unstable();
    }
    peers
}

/// Needed for `RawPnpmLockfile::lockfile_version` which may be a string or float.
#[allow(dead_code)]
fn version_as_string(v: &serde_yaml::Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
