//! Yarn v1 classic `yarn.lock` parser (custom indented text format).
//!
//! Yarn classic uses a custom indented key-value format (not YAML). Each entry
//! begins with one or more `name@range:` keys followed by indented fields.
//! Multi-range keys are split on `, ` to extract the canonical package name.

use std::collections::BTreeMap;

use super::{key_packages, Keying};
use crate::error::LockfileError;
use crate::parser::LockfileParser;
use crate::types::{LockfileFormat, PackageSnapshot, ParsedLockfile};

/// Parser adapter for Yarn v1 classic `yarn.lock` files.
///
/// Yarn classic uses a custom indented key-value format (not YAML). Each entry
/// begins with one or more `name@range:` keys followed by indented fields.
pub struct YarnClassicParser;

impl LockfileParser for YarnClassicParser {
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::Instance)
    }

    fn parse_by_name(&self, content: &str) -> Result<ParsedLockfile, LockfileError> {
        self.parse_keyed(content, Keying::NameFirst)
    }
}

impl YarnClassicParser {
    /// Parses Yarn v1 `yarn.lock` content.
    ///
    /// The format uses `name@range:` keys with indented `version`, `resolved`,
    /// `integrity`, and `dependencies` fields. Multi-range keys produce one
    /// entry per key variant (or one per resolved version after deduplication).
    fn parse_keyed(&self, content: &str, keying: Keying) -> Result<ParsedLockfile, LockfileError> {
        let packages = parse_yarn_v1(content, keying)?;
        Ok(ParsedLockfile {
            format: LockfileFormat::YarnClassic,
            packages,
        })
    }
}

/// Parses the yarn v1 custom text format.
///
/// The format is:
/// ```text
/// # yarn lockfile v1
///
/// name@range:
///   version "x.y.z"
///   resolved "url"
///   integrity sha512-...
///   dependencies:
///     dep "range"
/// ```
fn parse_yarn_v1(
    content: &str,
    keying: Keying,
) -> Result<std::collections::HashMap<String, PackageSnapshot>, LockfileError> {
    let mut result = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];

        // Skip blank lines and comments.
        if line.is_empty() || line.starts_with('#') {
            i += 1;
            continue;
        }

        // A non-indented, non-comment line that ends with `:` is an entry header.
        if !line.starts_with(' ') && line.trim_end().ends_with(':') {
            // The header may contain multiple comma-separated `name@range` keys.
            let header = line.trim_end().trim_end_matches(':');

            // Parse the indented block that follows.
            let mut version = String::new();
            let mut integrity: Option<String> = None;
            let mut resolved_deps = BTreeMap::new();
            let mut in_deps = false;

            i += 1;
            while i < lines.len() {
                let field_line = lines[i];

                // End of block: empty line or non-indented line.
                if field_line.is_empty() || !field_line.starts_with(' ') {
                    break;
                }

                let trimmed = field_line.trim();

                if trimmed == "dependencies:" {
                    in_deps = true;
                    i += 1;
                    continue;
                }

                if in_deps {
                    // Dependency lines are indented more: `    dep "range"` or `    dep ^range`.
                    if field_line.starts_with("    ") {
                        if let Some((dep_name, dep_ver)) = parse_kv_line(trimmed) {
                            resolved_deps.insert(dep_name, dep_ver);
                        }
                        i += 1;
                        continue;
                    } else {
                        // Back to top-level fields.
                        in_deps = false;
                    }
                }

                if trimmed.starts_with("version ") {
                    version = extract_quoted_or_bare(trimmed, "version ");
                } else if let Some(rest) = trimmed.strip_prefix("integrity ") {
                    integrity = Some(rest.trim().to_string());
                }
                // `resolved` is not needed for hashing — skip it.

                i += 1;
            }

            // Derive canonical package names from all the keys in the header.
            // Key format: `"@scope/name@range"` or `name@range` (possibly quoted).
            for raw_key in header.split(", ") {
                let key = raw_key.trim().trim_matches('"');
                let name = extract_package_name_from_key(key);

                result.push((
                    format!("{name}@{version}"),
                    PackageSnapshot {
                        name: name.to_string(),
                        version: version.clone(),
                        integrity: integrity.clone(),
                        resolved_deps: resolved_deps.clone(),
                        pinned_deps: Default::default(),
                    },
                ));
            }

            continue;
        }

        i += 1;
    }

    Ok(key_packages(result, keying))
}

/// Extracts the package name (without range) from a yarn key like `name@^1.0.0`.
///
/// Handles scoped packages (`@scope/name@range`) by finding the last `@` that
/// isn't the scope prefix.
fn extract_package_name_from_key(key: &str) -> &str {
    if let Some(stripped) = key.strip_prefix('@') {
        // Scoped package: find the `@` after the scope/name part.
        if let Some(at) = stripped.find('@') {
            return &key[..at + 1]; // Include the leading `@`.
        }
        return key;
    }
    // Unscoped: find the first `@`.
    if let Some(at) = key.find('@') {
        return &key[..at];
    }
    key
}

/// Extracts a value from a line like `version "1.0.0"` or `version 1.0.0`.
fn extract_quoted_or_bare(line: &str, prefix: &str) -> String {
    let rest = line[prefix.len()..].trim();
    rest.trim_matches('"').to_string()
}

/// Parses a `key "value"` or `key value` line into `(key, value)`.
fn parse_kv_line(line: &str) -> Option<(String, String)> {
    // Dependency lines look like: `dep-name "^1.0.0"` or `dep-name ^1.0.0`.
    let line = line.trim();

    // Split on first space.
    let sp = line.find(' ')?;
    let name = line[..sp].trim_matches('"').to_string();
    let value = line[sp + 1..].trim().trim_matches('"').to_string();

    Some((name, value))
}
