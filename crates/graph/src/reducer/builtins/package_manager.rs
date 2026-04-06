//! SpecifierReducer that resolves bare package specifiers against lockfile data.
//!
//! Uses a [`LockfileDependencyIndex`] to check whether a bare import like
//! `"lodash"` or `"@scope/pkg"` is an installed dependency. If found, the
//! specifier resolves as `External`. If not found, the reducer skips so
//! downstream reducers (e.g. WorkspaceReducer) can try.

use std::path::Path;

use xxhash_rust::xxh64::xxh64;

use filescope_resolver::dependency_index::{DependencyIndex, LockfileDependencyIndex};

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// SpecifierReducer that validates bare specifiers against a lockfile dependency index.
///
/// For bare specifiers like `"lodash"`, `"@scope/pkg"`, or `"lodash/merge"`,
/// extracts the package name and looks it up in the [`LockfileDependencyIndex`].
/// If found, returns [`SpecifierResolution::External`]. If not found, returns
/// [`SpecifierResolution::Skip`] to let downstream reducers (e.g. `WorkspaceReducer`)
/// handle it.
///
/// Relative specifiers (`./`, `../`, `.`) and Node.js built-in specifiers
/// (`node:*`) are skipped unconditionally.
#[derive(Debug)]
pub struct PackageManagerReducer {
    /// The lockfile-based dependency index used for package lookups.
    index: LockfileDependencyIndex,
}

impl PackageManagerReducer {
    /// Creates a new reducer backed by the given dependency index.
    pub fn new(index: LockfileDependencyIndex) -> Self {
        Self { index }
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
        _ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Skip relative specifiers — handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        // Skip Node.js built-in specifiers.
        if specifier.starts_with("node:") {
            return SpecifierResolution::Skip;
        }

        // Extract package name from bare specifier.
        let pkg_name = extract_package_name(specifier);

        // Look up in the dependency index.
        if self.index.lookup(pkg_name).is_some() {
            SpecifierResolution::External {
                package_name: pkg_name.to_string(),
            }
        } else {
            // Not in lockfile — skip so other reducers can try (e.g. workspace packages).
            SpecifierResolution::Skip
        }
    }

    fn context_fingerprint(&self, _ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        let debug_str = format!("{:?}", self.index);
        Some(xxh64(debug_str.as_bytes(), 0).to_le_bytes())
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
