//! Core lockfile types used throughout the lockfile crate.
//!
//! These types form the lingua franca between the format-specific parsers, the
//! composite hasher, and the diff engine. All lockfile formats are normalised
//! into [`PackageSnapshot`] values and collected in a [`ParsedLockfile`].

use std::collections::{BTreeMap, HashMap};

/// Identifies the lockfile format so callers can select the right parser.
///
/// Format detection is filename-based: `package-lock.json` → [`Npm`],
/// `pnpm-lock.yaml` → [`Pnpm`], `yarn.lock` → [`YarnClassic`] (the parser
/// itself probes for `__metadata` to distinguish berry), `bun.lock` → [`Bun`].
///
/// [`Npm`]: LockfileFormat::Npm
/// [`Pnpm`]: LockfileFormat::Pnpm
/// [`YarnClassic`]: LockfileFormat::YarnClassic
/// [`Bun`]: LockfileFormat::Bun
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockfileFormat {
    /// npm `package-lock.json` (v1, v2, v3).
    Npm,
    /// pnpm `pnpm-lock.yaml` (lockfileVersion 6 and 9).
    Pnpm,
    /// Yarn v1 `yarn.lock` (custom indented format).
    YarnClassic,
    /// Yarn berry `yarn.lock` (v2+ YAML with `__metadata` key).
    YarnBerry,
    /// Bun `bun.lock` (JSONC array-based format).
    Bun,
}

/// A point-in-time snapshot of a single package's identity within a lockfile.
///
/// All lockfile formats are normalised into this structure. The `resolved_deps`
/// map includes regular dependencies, peer dependencies, and optional
/// dependencies — everything that affects runtime behaviour. Using [`BTreeMap`]
/// ensures stable iteration order, which is required for deterministic hashing.
///
/// # Why `resolved_deps` rather than separate dep categories?
///
/// The composite hash only needs to know *which* packages are in the resolved
/// subtree and their versions. Keeping them in a single map simplifies the
/// hashing algorithm and avoids category-specific branching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageSnapshot {
    /// Package name (e.g. `"lodash"`, `"@trpc/server"`).
    pub name: String,
    /// Resolved version string (e.g. `"4.17.21"`).
    pub version: String,
    /// Registry integrity hash (e.g. `"sha512-..."`), if present in the lockfile.
    /// May be absent for workspace links or local file: dependencies.
    pub integrity: Option<String>,
    /// Resolved dependency versions: `dep_name → version`.
    /// Includes regular, peer, and optional deps where the lockfile records them.
    pub resolved_deps: BTreeMap<String, String>,
    /// Dependencies whose version names one peer instance (pnpm v6). A
    /// declared range in `resolved_deps` can replace that version.
    pub pinned_deps: BTreeMap<String, String>,
}

/// All package snapshots extracted from a single lockfile file.
///
/// The `packages` map is keyed by the package name (e.g. `"lodash"`).
/// For formats that store multiple versions of the same package (e.g. pnpm
/// with content-addressable storage), the key includes a version discriminator
/// so that each entry is unique.
#[derive(Debug, Clone)]
pub struct ParsedLockfile {
    /// The format this lockfile was parsed from.
    pub format: LockfileFormat,
    /// All packages keyed by their canonical name (or `name@version` for
    /// formats that may have multiple versions of the same package).
    pub packages: HashMap<String, PackageSnapshot>,
}

/// BLAKE3 composite hash of a package's identity plus its transitive dependency tree.
///
/// The hash covers: `name + version + integrity + sorted(dep_name + composite(dep) ...)`.
/// This means two packages with the same hash are semantically identical — their own
/// contents and all their transitive dependencies resolve to the same bytes.
///
/// BLAKE3 is chosen for speed (~10× faster than SHA-256) and because the 32-byte
/// output is small enough to fit in stack-allocated arrays.
///
/// # Example
///
/// ```
/// use soll_lockfile::types::PackageCompositeHash;
///
/// let h1 = PackageCompositeHash::from_bytes(b"hello");
/// let h2 = PackageCompositeHash::from_bytes(b"hello");
/// assert_eq!(h1, h2);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PackageCompositeHash(pub [u8; 32]);

impl PackageCompositeHash {
    /// Computes a BLAKE3 hash of `data` and wraps it in [`PackageCompositeHash`].
    ///
    /// Use this to hash raw byte slices constructed from a package's identity
    /// fields. The caller is responsible for building a deterministic byte
    /// representation before calling this function.
    pub fn from_bytes(data: &[u8]) -> Self {
        let hash = blake3::hash(data);
        Self(*hash.as_bytes())
    }
}

impl std::fmt::Display for PackageCompositeHash {
    /// Formats the hash as a lowercase hex string (64 characters).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for byte in &self.0 {
            write!(f, "{:02x}", byte)?;
        }
        Ok(())
    }
}
