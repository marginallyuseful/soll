//! SpecifierReducer that resolves imports by probing TypeScript extensions.
//!
//! Handles extensionless specifiers, .js→.ts remapping, and index file fallback.
//! Delegates to [`filescope_resolver::extension_probing`] for the actual
//! filesystem probing.

use std::path::Path;

use filescope_core::path::{normalize_path, RootRelativePath};
use filescope_core::FileId;
use filescope_resolver::extension_probing::{
    probe_extensions, probe_extensions_with_index, probe_extensions_with_index_parts,
    probe_extensions_with_set, probe_extensions_with_set_parts,
};

use xxhash_rust::xxh64::xxh64;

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
        if !specifier.starts_with("./")
            && !specifier.starts_with("../")
            && specifier != "."
            && specifier != ".."
        {
            return SpecifierResolution::Skip;
        }

        // Strip the leading `./` prefix so that joining with the directory
        // does not produce `dir/./a` (which differs from `dir/a` in the
        // string interner). `../` traversal is preserved for correct resolution.
        let stripped = specifier.strip_prefix("./").unwrap_or(specifier);

        // Fastest path: use the pre-built extension index for single-lookup
        // resolution, falling back to the file set or VFS when not available.
        if let Some(idx) = ctx.extension_index {
            let dir_str = from_file.parent().and_then(|d| d.to_str()).unwrap_or("");

            let resolved = if stripped.contains("..") {
                let base_path = Path::new(dir_str).join(stripped);
                let normalized = normalize_path(&base_path);
                let s = normalized.to_string_lossy();
                probe_extensions_with_index(&s, idx)
            } else {
                probe_extensions_with_index_parts(dir_str, stripped, idx)
            };

            match resolved {
                Some(resolved_str) => {
                    let file_id = FileId::new(ctx.interner.intern(resolved_str));
                    SpecifierResolution::Resolved { file_id }
                }
                None => SpecifierResolution::Unresolved,
            }
        } else if let Some(set) = ctx.file_set {
            // Use the pre-built file set for O(1) lookups when available.
            let dir_str = from_file.parent().and_then(|d| d.to_str()).unwrap_or("");

            let resolved = if stripped.contains("..") {
                let base_path = Path::new(dir_str).join(stripped);
                let normalized = normalize_path(&base_path);
                let s = normalized.to_string_lossy();
                probe_extensions_with_set(&s, set)
            } else {
                probe_extensions_with_set_parts(dir_str, stripped, set)
            };

            match resolved {
                Some(resolved_str) => {
                    let file_id = FileId::new(ctx.interner.intern(&resolved_str));
                    SpecifierResolution::Resolved { file_id }
                }
                None => SpecifierResolution::Unresolved,
            }
        } else {
            // VFS fallback — use Path-based probe with absolute paths for filesystem
            // access, then strip root to get a root-relative FileId.
            let dir = from_file.parent().unwrap_or(Path::new(""));
            let base = dir.join(stripped);
            let abs_base = ctx.root.join(&base);
            match probe_extensions(&abs_base, ctx.vfs) {
                Some(resolved_path) => {
                    let normalized = normalize_path(&resolved_path);
                    if let Some(rel) = RootRelativePath::from_absolute(&normalized, ctx.root) {
                        let file_id = FileId::from_root_relative(&rel, ctx.interner);
                        SpecifierResolution::Resolved { file_id }
                    } else {
                        SpecifierResolution::Unresolved
                    }
                }
                None => SpecifierResolution::Unresolved,
            }
        }
    }

    /// Returns a fingerprint derived from the file-set cardinality.
    ///
    /// When files are added or removed, the cardinality changes and the
    /// fingerprint changes, invalidating all cached extension-probe results.
    /// Returns `None` when no file_set is available (VFS-only mode).
    fn context_fingerprint(&self, ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        ctx.file_set.map(|set| {
            let cardinality = set.len() as u64;
            xxh64(&cardinality.to_le_bytes(), 0).to_le_bytes()
        })
    }
}
