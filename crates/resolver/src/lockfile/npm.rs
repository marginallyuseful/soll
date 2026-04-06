//! npm `package-lock.json` parsing into [`LockfileDependencyIndex`].
//!
//! Delegates to [`filescope_lockfile::parsers::npm::NpmLockfileParser`] for the
//! actual JSON parsing, then converts the result into a dependency index.

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::npm::NpmLockfileParser;
use filescope_lockfile::LockfileError;

use crate::dependency_index::LockfileDependencyIndex;
use crate::lockfile::parsed_lockfile_to_index;

/// Parses npm `package-lock.json` content into a [`LockfileDependencyIndex`].
///
/// Supports v1 (uses `dependencies` key), v2, and v3 (both use `packages` key
/// with `node_modules/<name>` path prefixes). Workspace link entries and `file:`
/// protocol dependencies are filtered out.
pub fn parse_npm_lockfile(content: &str) -> Result<LockfileDependencyIndex, LockfileError> {
    let parsed = NpmLockfileParser.parse(content)?;
    Ok(parsed_lockfile_to_index(&parsed))
}
