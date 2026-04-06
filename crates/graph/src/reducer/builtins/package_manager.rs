//! SpecifierReducer that resolves bare package specifiers against lockfile data.
//!
//! Auto-detects and lazily loads the project lockfile (pnpm, npm, yarn, bun)
//! from `ctx.root` via `ctx.vfs` on first use. Uses the resulting
//! [`LockfileDependencyIndex`] to check whether a bare import like
//! `"lodash"` or `"@scope/pkg"` is an installed dependency. If found, the
//! specifier resolves as `External`. If not found, the reducer skips so
//! downstream reducers (e.g. WorkspaceReducer) can try.

use std::cell::RefCell;
use std::path::Path;

use filescope_resolver::dependency_index::{DependencyIndex, LockfileDependencyIndex};
use filescope_resolver::lockfile::{load_dependency_index, lockfile_content_hash};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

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
/// Relative specifiers (`./`, `../`, `.`) and Node.js built-in specifiers
/// (`node:*`) are skipped unconditionally.
pub struct PackageManagerReducer {
    /// Lazily-loaded lockfile dependency index. `None` before first use,
    /// `Some(None)` when no lockfile was found, `Some(Some(index))` when loaded.
    index: RefCell<Option<Option<LockfileDependencyIndex>>>,
}

impl std::fmt::Debug for PackageManagerReducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageManagerReducer").finish()
    }
}

impl PackageManagerReducer {
    /// Creates a new reducer with no pre-loaded index.
    ///
    /// The lockfile is auto-detected and loaded lazily on first
    /// `resolve_specifier` call from `ctx.root` / `ctx.vfs`.
    pub fn new() -> Self {
        Self {
            index: RefCell::new(None),
        }
    }

    /// Ensures the dependency index is loaded, returning a borrow guard.
    ///
    /// On first call, reads the lockfile from `ctx.root` via `ctx.vfs` using
    /// [`load_dependency_index`]. The result is cached for subsequent calls.
    /// Parse errors are silently treated as "no lockfile" to avoid blocking
    /// the pipeline on a malformed lockfile.
    fn ensure_loaded(&self, ctx: &ReducerContext<'_>) {
        if self.index.borrow().is_some() {
            return;
        }
        let loaded = load_dependency_index(ctx.root, ctx.vfs).ok().flatten();
        *self.index.borrow_mut() = Some(loaded);
    }
}

impl Default for PackageManagerReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for PackageManagerReducer {
    fn name(&self) -> &str {
        "PackageManager"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Skip relative specifiers — handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        // Skip Node.js built-in specifiers.
        if specifier.starts_with("node:") {
            return SpecifierResolution::Skip;
        }

        // Lazily load the lockfile index.
        self.ensure_loaded(ctx);

        let borrow = self.index.borrow();
        let Some(Some(index)) = borrow.as_ref() else {
            // No lockfile found — skip all bare specifiers.
            return SpecifierResolution::Skip;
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

    fn context_fingerprint(&self, ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        // Hash the raw lockfile content rather than the parsed index.
        // This avoids needing to load+parse just for fingerprinting, and
        // correctly invalidates the cache when the lockfile changes on disk.
        lockfile_content_hash(ctx.root, ctx.vfs)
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
