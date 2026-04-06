//! Yarn v1 classic `yarn.lock` parsing into [`LockfileDependencyIndex`].
//!
//! Delegates to [`filescope_lockfile::parsers::yarn_classic::YarnClassicParser`]
//! for the actual text format parsing, then converts the result into a dependency
//! index.

use filescope_lockfile::parser::LockfileParser;
use filescope_lockfile::parsers::yarn_classic::YarnClassicParser;
use filescope_lockfile::LockfileError;

use crate::dependency_index::LockfileDependencyIndex;
use crate::lockfile::parsed_lockfile_to_index;

/// Parses Yarn v1 classic `yarn.lock` content into a [`LockfileDependencyIndex`].
///
/// The format uses `name@range:` keys with indented `version`, `resolved`,
/// `integrity`, and `dependencies` fields.
pub fn parse_yarn1_lockfile(content: &str) -> Result<LockfileDependencyIndex, LockfileError> {
    let parsed = YarnClassicParser.parse(content)?;
    Ok(parsed_lockfile_to_index(&parsed))
}
