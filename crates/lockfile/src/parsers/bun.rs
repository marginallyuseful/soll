//! Bun `bun.lock` lockfile parser (JSONC array-based format).
//!
//! Bun lockfiles use JSONC (JSON with `//` and `/* */` comments). Package entries
//! are arrays: `[resolved_string, registry_url, metadata_object, integrity]`.
//! The metadata object at array position `[2]` contains `dependencies` and
//! `peerDependencies` maps.

use std::collections::BTreeMap;

use serde_json::Value;
use soll_core::json::sorted_entries;

use crate::error::LockfileError;
use crate::parser::LockfileParser;
use crate::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

/// Parser adapter for Bun `bun.lock` files.
///
/// Bun lockfiles use JSONC (JSON with comments). Package entries are arrays:
/// `[resolved_string, registry_url, metadata_object, integrity]`. The
/// metadata object at position `[2]` contains `dependencies` and
/// `peerDependencies` maps.
pub struct BunLockfileParser;

impl LockfileParser for BunLockfileParser {
    /// Parses Bun `bun.lock` JSONC content.
    ///
    /// Strips `//` and `/* */` comments before delegating to `serde_json`.
    /// Extracts name and version from the resolved string at array position `[0]`,
    /// and integrity from position `[3]`.
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        let stripped = strip_jsonc_comments(content);
        let root: Value =
            serde_json::from_str(&stripped).map_err(|e| LockfileError::Parse(e.to_string()))?;

        let packages_map = match root.get("packages").and_then(Value::as_object) {
            Some(m) => m,
            None => {
                return Ok(ParsedLockfile {
                    format: LockfileFormat::Bun,
                    packages: std::collections::HashMap::new(),
                })
            }
        };

        let mut packages = std::collections::HashMap::new();

        for (pkg_key, entry) in sorted_entries(packages_map) {
            let arr = match entry.as_array() {
                Some(a) => a,
                None => continue,
            };

            // position [0]: "name@version"
            let resolved_str = arr.first().and_then(Value::as_str).unwrap_or("");
            let (name, version) = split_name_version(resolved_str);
            if name.is_empty() {
                continue;
            }

            // position [3]: integrity hash string
            let integrity = arr.get(3).and_then(Value::as_str).and_then(|s| {
                if s.is_empty() {
                    None
                } else {
                    Some(s.to_string())
                }
            });

            // position [2]: metadata object with dependencies and peerDependencies
            let resolved_deps = arr.get(2).map(extract_bun_deps).unwrap_or_default();

            // Use the map key (pkg_key) as canonical name to handle scoped packages.
            let canonical = if pkg_key.is_empty() {
                name
            } else {
                pkg_key.as_str()
            };

            packages.insert(
                canonical.to_string(),
                PackageSnapshot {
                    name: canonical.to_string(),
                    version: version.to_string(),
                    integrity,
                    resolved_deps,
                },
            );
        }

        Ok(ParsedLockfile {
            format: LockfileFormat::Bun,
            packages,
        })
    }
}

/// Splits a `"name@version"` string into `(name, version)`.
///
/// Handles scoped packages: `"@scope/pkg@1.2.3"` → `("@scope/pkg", "1.2.3")`.
fn split_name_version(s: &str) -> (&str, &str) {
    if let Some(stripped) = s.strip_prefix('@') {
        // Scoped: find the `@` after the scope/name part.
        if let Some(at) = stripped.find('@') {
            return (&s[..at + 1], &s[at + 2..]);
        }
        return (s, "");
    }
    if let Some(at) = s.find('@') {
        (&s[..at], &s[at + 1..])
    } else {
        (s, "")
    }
}

/// Extracts `dependencies` and `peerDependencies` from the metadata object
/// at array position `[2]`.
fn extract_bun_deps(metadata: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();

    for key in &["dependencies", "peerDependencies"] {
        if let Some(Value::Object(deps)) = metadata.get(key) {
            for (name, ver) in sorted_entries(deps) {
                if let Some(v) = ver.as_str() {
                    map.insert(name.clone(), v.to_string());
                }
            }
        }
    }

    map
}

/// Strips JSONC-style comments (`//` single-line and `/* */` block) from a string.
///
/// This is a minimal comment stripper — it handles common bun.lock comment
/// patterns without a full JSONC parser. String literals containing `//` or `/*`
/// are handled by tracking whether we're inside a double-quoted string.
fn strip_jsonc_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0;
    let mut in_string = false;

    while i < len {
        let c = chars[i];

        if in_string {
            out.push(c);
            if c == '\\' && i + 1 < len {
                // Escape sequence: skip next char.
                i += 1;
                out.push(chars[i]);
            } else if c == '"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if c == '"' {
            in_string = true;
            out.push(c);
            i += 1;
            continue;
        }

        if c == '/' && i + 1 < len {
            let next = chars[i + 1];

            if next == '/' {
                // Single-line comment: skip until end of line.
                i += 2;
                while i < len && chars[i] != '\n' {
                    i += 1;
                }
                continue;
            }

            if next == '*' {
                // Block comment: skip until `*/`.
                i += 2;
                while i + 1 < len && !(chars[i] == '*' && chars[i + 1] == '/') {
                    i += 1;
                }
                i += 2; // Skip the closing `*/`.
                continue;
            }
        }

        out.push(c);
        i += 1;
    }

    out
}
