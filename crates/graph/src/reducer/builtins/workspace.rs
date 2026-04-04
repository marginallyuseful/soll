//! SpecifierReducer that resolves bare package specifiers to workspace packages.
//!
//! Handles workspace package lookup, subpath exports, and entry point resolution
//! by delegating to the existing TypeScript resolver logic.

use std::path::Path;

use xxhash_rust::xxh64::xxh64;

use filescope_core::{FileId, InternerExt};
use filescope_resolver::typescript::resolve_workspace_package;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves bare package specifiers to workspace packages.
///
/// Skips relative specifiers (those starting with `./`, `../`, or `.`).
/// For bare specifiers like `"@scope/pkg"` or `"utils"`, looks up the
/// workspace topology to find a matching package.
#[derive(Debug)]
pub struct WorkspaceReducer;

impl WorkspaceReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for WorkspaceReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for WorkspaceReducer {
    fn name(&self) -> &str {
        "Workspace"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Skip relative specifiers — those are handled by ExtensionProbeReducer.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        // Extract the package name from the specifier.
        // Scoped: "@scope/name/sub" → "@scope/name"
        // Unscoped: "name/sub" → "name"
        let pkg_name = if specifier.starts_with('@') {
            // Scoped package: take first two segments
            let mut parts = specifier.splitn(3, '/');
            let scope = parts.next().unwrap_or(specifier);
            match parts.next() {
                Some(name) => {
                    // Reconstruct "@scope/name"
                    let end = scope.len() + 1 + name.len();
                    &specifier[..end]
                }
                None => specifier,
            }
        } else {
            // Unscoped: take first segment
            specifier.split('/').next().unwrap_or(specifier)
        };

        match resolve_workspace_package(pkg_name, ctx.topology, ctx.vfs) {
            Some(resolved_path) => {
                let file_id = FileId::new(ctx.interner.intern_path(&resolved_path));
                SpecifierResolution::Resolved { file_id }
            }
            None => {
                // Not a workspace package — mark as external.
                SpecifierResolution::External {
                    package_name: pkg_name.to_string(),
                }
            }
        }
    }

    /// Returns a fingerprint derived from the workspace topology.
    ///
    /// When workspace packages, entry points, or exports maps change, the
    /// topology's debug representation changes and the fingerprint changes,
    /// invalidating all cached workspace resolution results.
    fn context_fingerprint(&self, ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        let debug_str = format!("{:?}", ctx.topology);
        Some(xxh64(debug_str.as_bytes(), 0).to_le_bytes())
    }
}
