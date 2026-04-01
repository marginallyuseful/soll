//! SpecifierReducer that resolves imports by probing TypeScript extensions.
//!
//! Handles extensionless specifiers, .js→.ts remapping, and index file fallback.
//! Delegates to [`filescope_resolver::extension_probing::probe_extensions`] for
//! the actual filesystem probing.

use std::path::Path;

use filescope_core::{FileId, InternerExt};
use filescope_resolver::extension_probing::probe_extensions;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// SpecifierReducer that resolves relative imports by probing TypeScript extensions.
///
/// Only handles specifiers starting with `./` or `../`. Bare specifiers
/// (e.g. `"react"`) are skipped for the workspace reducer to handle.
#[derive(Debug)]
pub struct ExtensionProbeReducer;

impl ExtensionProbeReducer {
    /// Create a new instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ExtensionProbeReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for ExtensionProbeReducer {
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle relative specifiers.
        if !specifier.starts_with("./") && !specifier.starts_with("../") && specifier != "." {
            return SpecifierResolution::Skip;
        }

        let dir = from_file.parent().unwrap_or(Path::new(""));
        let base = dir.join(specifier);

        match probe_extensions(&base, ctx.vfs) {
            Some(resolved_path) => {
                let file_id = FileId::new(ctx.interner.intern_path(&resolved_path));
                SpecifierResolution::Resolved {
                    file_id,
                    path: resolved_path,
                }
            }
            None => SpecifierResolution::Unresolved,
        }
    }
}
