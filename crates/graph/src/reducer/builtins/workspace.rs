//! SpecifierReducer that resolves bare package specifiers to workspace packages.
//!
//! Handles workspace package lookup, subpath exports, and entry point resolution
//! by delegating to the existing TypeScript resolver logic.

use std::path::Path;

use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::typescript::resolve_workspace_package;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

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

    /// Workspace package resolution depends on workspace topology (package.json
    /// files and their declared names/exports), not on individual source file
    /// contents. Results are safe to reuse across source-only changes and must
    /// only be discarded when the topology invalidation key changes.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::TopologyDependent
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

        // Skip GHA virtual node specifiers (e.g. `.github/workflows/ci.yml#scope`).
        // These use `#` as a fragment separator to reference individual CI jobs within
        // a workflow file. They are not package specifiers and would be misclassified
        // as external packages if not skipped here.
        if specifier.contains('#') {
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
                if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
                    let file_id = FileId::from_root_relative(&rel, ctx.interner);
                    SpecifierResolution::Resolved { file_id }
                } else {
                    SpecifierResolution::Unresolved
                }
            }
            None => {
                // Not a workspace package — mark as external.
                SpecifierResolution::External {
                    package_name: pkg_name.to_string(),
                }
            }
        }
    }
}
