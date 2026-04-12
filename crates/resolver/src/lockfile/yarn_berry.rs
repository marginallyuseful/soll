//! Yarn berry (v2+) `yarn.lock` parsing into [`LockfileDependencyIndex`].
//!
//! Delegates to [`soll_lockfile::parsers::yarn_berry::YarnBerryParser`]
//! for the actual YAML parsing, then converts the result into a dependency index.

use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::yarn_berry::YarnBerryParser;
use soll_lockfile::LockfileError;

use crate::dependency_index::LockfileDependencyIndex;
use crate::lockfile::parsed_lockfile_to_index;

/// Parses Yarn berry (v2+) `yarn.lock` content into a [`LockfileDependencyIndex`].
///
/// Detects berry format via the `__metadata` top-level key. Parses the YAML
/// structure, skips `__metadata`, and extracts package entries.
pub fn parse_yarn_berry_lockfile(content: &str) -> Result<LockfileDependencyIndex, LockfileError> {
    let parsed = YarnBerryParser.parse(content)?;
    Ok(parsed_lockfile_to_index(&parsed))
}
