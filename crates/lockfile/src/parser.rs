//! LockfileParser trait and format dispatch.
//!
//! This module defines the port trait that all lockfile adapters implement, plus
//! the [`parser_for_path`] and [`detect_format`] dispatch functions that select
//! the correct adapter by filename.

use std::path::Path;

use crate::error::LockfileError;
use crate::types::{LockfileFormat, PackageCompositeHash, ParsedLockfile};

/// Port: the lockfile parsing contract implemented by every format adapter.
///
/// Each lockfile format (npm, pnpm, yarn classic, yarn berry, bun) provides
/// exactly one `LockfileParser` adapter. The trait is object-safe so that
/// [`parser_for_path`] can return `Box<dyn LockfileParser>` without infecting
/// call sites with format-specific generics.
pub trait LockfileParser {
    /// Parses the full text content of a lockfile into a [`ParsedLockfile`].
    ///
    /// `content` is the raw UTF-8 string read from disk. The parser extracts
    /// all package entries and normalises them into [`PackageSnapshot`] values.
    ///
    /// [`PackageSnapshot`]: crate::types::PackageSnapshot
    fn parse(&self, content: &str) -> Result<ParsedLockfile, LockfileError>;

    /// Parses `content` and also returns the hash of the part of the file that
    /// describes the install environment instead of a package.
    ///
    /// The pnpm package manager and config dependencies of a two-document
    /// pnpm lockfile are such a part. The default implementation has no
    /// environment part and returns `None` for the hash.
    fn parse_with_environment(
        &self,
        content: &str,
    ) -> Result<(ParsedLockfile, Option<PackageCompositeHash>), LockfileError> {
        Ok((self.parse(content)?, None))
    }
}

/// Detects the lockfile format from a file path and returns the matching parser.
///
/// Detection is purely filename-based: `package-lock.json` → npm,
/// `pnpm-lock.yaml` → pnpm, `yarn.lock` → yarn (v1 or berry, determined inside
/// the parser by probing `__metadata`), `bun.lock` → bun.
///
/// Returns `None` for unrecognised filenames — the caller should handle this
/// as a graceful no-op rather than an error.
pub fn parser_for_path(path: &Path) -> Option<Box<dyn LockfileParser>> {
    use crate::parsers::{
        bun::BunLockfileParser, npm::NpmLockfileParser, pnpm::PnpmLockfileParser,
        yarn_berry::YarnBerryParser, yarn_classic::YarnClassicParser,
    };

    match path.file_name()?.to_str()? {
        "package-lock.json" => Some(Box::new(NpmLockfileParser)),
        "pnpm-lock.yaml" => Some(Box::new(PnpmLockfileParser)),
        "yarn.lock" => Some(Box::new(YarnClassicParser)),
        "bun.lock" => Some(Box::new(BunLockfileParser)),
        // yarn_berry is selected at runtime inside YarnClassicParser when
        // __metadata is detected — provide a direct path for explicit use.
        "yarn-berry.lock" => Some(Box::new(YarnBerryParser)),
        _ => None,
    }
}

/// Detects the [`LockfileFormat`] from a file path without constructing a parser.
///
/// Used when the caller only needs the format enum (e.g. for logging or
/// dispatch decisions) rather than a full parser object.
pub fn detect_format(path: &Path) -> Option<LockfileFormat> {
    match path.file_name()?.to_str()? {
        "package-lock.json" => Some(LockfileFormat::Npm),
        "pnpm-lock.yaml" => Some(LockfileFormat::Pnpm),
        "yarn.lock" => Some(LockfileFormat::YarnClassic),
        "bun.lock" => Some(LockfileFormat::Bun),
        _ => None,
    }
}
