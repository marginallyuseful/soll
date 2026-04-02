//! SpecifierReducer that resolves imports by probing TypeScript extensions.
//!
//! Handles extensionless specifiers, .js→.ts remapping, and index file fallback.
//! Delegates to [`filescope_resolver::extension_probing::probe_extensions`] for
//! the actual filesystem probing.

use std::path::Path;

use filescope_core::path::normalize_path;
use filescope_core::{FileId, InternerExt};
use filescope_resolver::extension_probing::{probe_extensions, probe_extensions_with_set};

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
    fn name(&self) -> &str {
        "ExtensionProbe"
    }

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
        // Strip the leading `./` prefix before joining so that
        // `dir.join("./a")` does not produce `dir/./a` (which differs from
        // `dir/a` in the string interner even though both refer to the same file).
        // We only strip `./` (current-directory prefix); `../` traversal is preserved
        // so that `import '../sibling'` continues to resolve correctly.
        let base = if let Some(stripped) = specifier.strip_prefix("./") {
            dir.join(stripped)
        } else {
            dir.join(specifier)
        };

        // Use the pre-built file set for O(1) lookups when available,
        // falling back to VFS stat calls when the set is absent.
        let resolved = if let Some(set) = ctx.file_set {
            probe_extensions_with_set(&base, set)
        } else {
            probe_extensions(&base, ctx.vfs)
        };

        match resolved {
            Some(resolved_path) => {
                let resolved_path = normalize_path(&resolved_path);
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
