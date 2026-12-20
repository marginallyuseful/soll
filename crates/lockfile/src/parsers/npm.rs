//! npm `package-lock.json` lockfile parser (v1, v2, v3).
//!
//! Supports v2/v3 (`packages` key with `node_modules/<name>` paths) and
//! v1 (`dependencies` key with nested objects). Entries with `link: true`
//! (workspace symlinks) or `file:` protocol are filtered out.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use crate::error::LockfileError;
use crate::parser::LockfileParser;
use crate::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

/// Parser adapter for npm `package-lock.json` files.
///
/// Supports lockfile versions 1 (uses `dependencies` key), 2, and 3 (both use
/// `packages` key with `node_modules/<name>` path prefixes).
pub struct NpmLockfileParser;

/// Raw npm lockfile structure for serde_json deserialization.
///
/// We use `Value` for the package entries because the schema differs between
/// v1 and v2/v3, so we handle both variants manually after the initial parse.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawNpmLockfile {
    #[serde(default)]
    lockfile_version: u32,
    /// v2/v3 format: keyed by `node_modules/<name>` or `""` for the root.
    #[serde(default)]
    packages: serde_json::Map<String, Value>,
    /// v1 format: keyed directly by package name.
    #[serde(default)]
    dependencies: serde_json::Map<String, Value>,
}

impl LockfileParser for NpmLockfileParser {
    /// Parses `package-lock.json` content.
    ///
    /// Detects v1 vs v2/v3 from `lockfileVersion`, then delegates to the
    /// appropriate extraction logic. Workspace link entries are filtered.
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        let raw: RawNpmLockfile =
            serde_json::from_str(content).map_err(|e| LockfileError::Parse(e.to_string()))?;

        let packages = if raw.lockfile_version >= 2 || !raw.packages.is_empty() {
            parse_v2_packages(&raw.packages)
        } else {
            parse_v1_dependencies(&raw.dependencies)
        };

        Ok(ParsedLockfile {
            format: LockfileFormat::Npm,
            packages,
        })
    }
}

/// Extracts packages from the v2/v3 `packages` map.
///
/// Keys are `node_modules/<name>` paths. The empty-string key (`""`) is the
/// root project and is skipped. Entries with `link: true` are workspace
/// symlinks and are excluded.
fn parse_v2_packages(
    packages: &serde_json::Map<String, Value>,
) -> std::collections::HashMap<String, PackageSnapshot> {
    let mut result = std::collections::HashMap::new();

    for (key, entry) in sorted_entries(packages) {
        // Skip root entry.
        if key.is_empty() {
            continue;
        }

        // Skip workspace link entries.
        if entry.get("link").and_then(Value::as_bool).unwrap_or(false) {
            continue;
        }

        // Skip file: protocol entries (local path dependencies).
        if let Some(resolved) = entry.get("resolved").and_then(Value::as_str) {
            if resolved.starts_with("file:") {
                continue;
            }
        }

        // Extract package name from the `node_modules/<name>` path.
        let name = extract_package_name_from_path(key);

        let version = entry
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let integrity = entry
            .get("integrity")
            .and_then(Value::as_str)
            .map(str::to_string);

        let resolved_deps = collect_deps_v2(entry);

        result.insert(
            name.to_string(),
            PackageSnapshot {
                name: name.to_string(),
                version,
                integrity,
                resolved_deps,
            },
        );
    }

    result
}

/// Extracts packages from the v1 `dependencies` map.
///
/// Keys are package names directly. Nested `requires` map serves as resolved deps.
fn parse_v1_dependencies(
    dependencies: &serde_json::Map<String, Value>,
) -> std::collections::HashMap<String, PackageSnapshot> {
    let mut result = std::collections::HashMap::new();
    collect_v1_recursive(dependencies, &mut result);
    result
}

/// Recursively processes v1 `dependencies` entries, including nested packages.
fn collect_v1_recursive(
    deps: &serde_json::Map<String, Value>,
    result: &mut std::collections::HashMap<String, PackageSnapshot>,
) {
    for (name, entry) in sorted_entries(deps) {
        let version = entry
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let integrity = entry
            .get("integrity")
            .and_then(Value::as_str)
            .map(str::to_string);

        // v1 uses "requires" for dependency versions.
        let resolved_deps = collect_string_map(entry.get("requires"));

        result.insert(
            name.clone(),
            PackageSnapshot {
                name: name.clone(),
                version,
                integrity,
                resolved_deps,
            },
        );

        // Recurse into nested dependencies (v1 nested hoisting).
        if let Some(nested) = entry.get("dependencies").and_then(Value::as_object) {
            collect_v1_recursive(nested, result);
        }
    }
}

fn sorted_entries(map: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_by_key(|(key, _)| *key);
    entries
}

/// Extracts the logical package name from a `node_modules/<name>` path key.
///
/// For scoped packages, the path looks like `node_modules/@scope/name`.
/// For deeply nested packages (hoisted): `node_modules/a/node_modules/b` → `b`.
fn extract_package_name_from_path(path: &str) -> &str {
    // Find the last `node_modules/` segment.
    if let Some(pos) = path.rfind("node_modules/") {
        &path[pos + "node_modules/".len()..]
    } else {
        path
    }
}

/// Collects `dependencies` and `peerDependencies` from a v2/v3 package entry
/// into a single `BTreeMap<String, String>`.
fn collect_deps_v2(entry: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();

    for key in &["dependencies", "peerDependencies", "optionalDependencies"] {
        if let Some(m) = entry.get(key).and_then(Value::as_object) {
            for (dep, ver) in m {
                if let Some(ver_str) = ver.as_str() {
                    map.insert(dep.clone(), ver_str.to_string());
                }
            }
        }
    }

    map
}

/// Converts a JSON object (or null) into a `BTreeMap<String, String>`.
///
/// Skips entries whose values are not strings.
fn collect_string_map(value: Option<&Value>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(Value::Object(obj)) = value {
        for (k, v) in obj {
            if let Some(s) = v.as_str() {
                map.insert(k.clone(), s.to_string());
            }
        }
    }
    map
}
