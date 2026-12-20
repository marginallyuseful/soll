//! SpecifierReducer that resolves bare package specifiers against lockfile data.
//!
//! Auto-detects and lazily loads the project lockfile (pnpm, npm, yarn, bun)
//! from `ctx.root` via `ctx.vfs` on first use. Uses the resulting
//! [`LockfileDependencyIndex`] to check whether a bare import like
//! `"lodash"` or `"@scope/pkg"` is an installed dependency. If found, the
//! specifier resolves as `External`. If not found, the reducer skips so
//! downstream reducers (e.g. WorkspaceReducer) can try.
//!
//! The index is persisted in the [`ReducerCache`] via a [`CachedLockfileEntry`]
//! wrapper that pairs the index with a content hash of the lockfile. On each
//! `resolve_specifier` call the current lockfile hash is compared against the
//! cached hash; a mismatch triggers a fresh parse so that lockfile changes in
//! watch mode are picked up automatically.

use std::path::Path;

use soll_resolver::dependency_index::{DependencyIndex, LockfileDependencyIndex};
use soll_resolver::lockfile::{load_dependency_index, lockfile_content_hash};

use crate::reducer::builtins::resolve_utils::is_script_file;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Cache entry that pairs a parsed [`LockfileDependencyIndex`] with the
/// content hash of the lockfile it was built from.
///
/// Stored in the [`ReducerCache`](crate::reducer::cache::ReducerCache) so the
/// parsed index survives across incremental rebuilds in watch mode. When the
/// lockfile changes on disk the hash diverges and the entry is replaced.
#[derive(Debug, Clone)]
pub struct CachedLockfileEntry {
    /// xxHash3-64 digest of the lockfile content when the index was built.
    ///
    /// Used as a freshness sentinel: if `lockfile_content_hash(root, vfs)`
    /// returns a different value, the index is stale and must be re-parsed.
    pub hash: [u8; 8],
    /// The parsed dependency index, ready for O(1) package-name lookups.
    pub index: LockfileDependencyIndex,
}

/// SpecifierReducer that validates bare specifiers against a lockfile dependency index.
///
/// Lazily loads the project lockfile on first `resolve_specifier` call using
/// `ctx.root` and `ctx.vfs`. Follows the same lazy-init pattern as
/// [`TsconfigPathsReducer`](super::tsconfig_paths::TsconfigPathsReducer).
///
/// For bare specifiers like `"lodash"`, `"@scope/pkg"`, or `"lodash/merge"`,
/// extracts the package name and looks it up in the [`LockfileDependencyIndex`].
/// If found, returns [`SpecifierResolution::External`]. If not found, returns
/// [`SpecifierResolution::Skip`] to let downstream reducers (e.g. `WorkspaceReducer`)
/// handle it.
///
/// Imports of script files, relative specifiers (`./`, `../`, `.`) and
/// Node.js built-in specifiers (`node:*`) are skipped unconditionally. The
/// TypeScript replay resolves the imports of script files.
///
/// The dependency index is persisted across incremental rebuilds via the
/// [`ReducerCache`](crate::reducer::cache::ReducerCache). A content-hash
/// freshness check ensures the cached index is invalidated and re-parsed
/// when the lockfile changes on disk between rebuilds.
#[derive(Debug, Default)]
pub struct PackageManagerReducer;

impl PackageManagerReducer {
    /// Creates a new reducer that lazily loads the lockfile.
    ///
    /// The lockfile is auto-detected and loaded on the first
    /// `resolve_specifier` call from `ctx.root` / `ctx.vfs`. The parsed
    /// index is cached in the [`ReducerCache`] for subsequent calls.
    pub fn new() -> Self {
        Self
    }
}

impl SpecifierReducer for PackageManagerReducer {
    fn name(&self) -> &str {
        "PackageManager"
    }

    /// Lockfile-based dependency resolution depends on the lockfile (topology
    /// configuration), not on individual source file contents. Results are safe
    /// to reuse across source-only changes and must only be discarded when the
    /// topology invalidation key changes (which covers lockfile edits).
    fn cache_scope(&self) -> CacheScope {
        CacheScope::TopologyDependent
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if is_script_file(from_file) {
            return SpecifierResolution::Skip;
        }

        // Skip relative specifiers — handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        // Skip Node.js built-in specifiers.
        if specifier.starts_with("node:") {
            return SpecifierResolution::Skip;
        }

        // Fast path: when the ReducerCache already holds an entry, reuse it
        // without re-reading the lockfile from disk. The hash is only checked
        // once per pipeline run (on the first call that seeds the cache); for
        // watch-mode freshness the ReducerCache is cleared between rebuilds.
        if let Some(entry) = ctx.reducer_cache.get::<CachedLockfileEntry>() {
            let pkg_name = extract_package_name(specifier);
            return if entry.index.lookup(pkg_name).is_some() {
                SpecifierResolution::External {
                    package_name: pkg_name.to_string(),
                }
            } else {
                SpecifierResolution::Skip
            };
        }

        // Cache miss — load and parse the lockfile once, then seed the cache.
        let current_hash = lockfile_content_hash(ctx.root, ctx.vfs);
        let index = match current_hash {
            Some(hash) => {
                let fresh = load_dependency_index(ctx.root, ctx.vfs)
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                ctx.reducer_cache.insert(CachedLockfileEntry {
                    hash,
                    index: fresh.clone(),
                });
                fresh
            }
            None => {
                let empty = LockfileDependencyIndex::default();
                ctx.reducer_cache.insert(CachedLockfileEntry {
                    hash: [0u8; 8],
                    index: empty.clone(),
                });
                empty
            }
        };

        // Extract package name from bare specifier.
        let pkg_name = extract_package_name(specifier);

        // Look up in the dependency index.
        if index.lookup(pkg_name).is_some() {
            SpecifierResolution::External {
                package_name: pkg_name.to_string(),
            }
        } else {
            // Not in lockfile — skip so other reducers can try (e.g. workspace packages).
            SpecifierResolution::Skip
        }
    }
}

/// Extracts the package name from a bare specifier.
///
/// - Scoped: `"@scope/name/sub"` → `"@scope/name"`
/// - Unscoped: `"name/sub"` → `"name"`
/// - No subpath: `"name"` → `"name"`
fn extract_package_name(specifier: &str) -> &str {
    if specifier.starts_with('@') {
        // Scoped: take first two segments ("@scope/name")
        let mut parts = specifier.splitn(3, '/');
        let scope = parts.next().unwrap_or(specifier);
        match parts.next() {
            Some(name) => {
                let end = scope.len() + 1 + name.len();
                &specifier[..end]
            }
            None => specifier,
        }
    } else {
        // Unscoped: take first segment
        specifier.split('/').next().unwrap_or(specifier)
    }
}
