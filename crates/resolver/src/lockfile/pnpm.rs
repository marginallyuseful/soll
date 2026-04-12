//! pnpm `pnpm-lock.yaml` parsing into [`LockfileDependencyIndex`].
//!
//! Delegates to [`soll_lockfile::parsers::pnpm::PnpmLockfileParser`] for the
//! actual YAML parsing, then converts the result into a dependency index.

use soll_lockfile::parser::LockfileParser;
use soll_lockfile::parsers::pnpm::PnpmLockfileParser;
use soll_lockfile::LockfileError;

use crate::dependency_index::LockfileDependencyIndex;
use crate::lockfile::parsed_lockfile_to_index;

/// Parses pnpm `pnpm-lock.yaml` content into a [`LockfileDependencyIndex`].
///
/// Supports lockfileVersion 6 (keys like `/name@version`) and 9 (keys like
/// `name@version`). Workspace packages are filtered by checking for
/// directory/link resolution types.
pub fn parse_pnpm_lockfile(content: &str) -> Result<LockfileDependencyIndex, LockfileError> {
    let parsed = PnpmLockfileParser.parse(content)?;
    Ok(parsed_lockfile_to_index(&parsed))
}
