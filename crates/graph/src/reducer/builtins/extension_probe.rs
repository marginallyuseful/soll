//! SpecifierReducer that resolves imports by probing TypeScript extensions.
//!
//! Handles extensionless specifiers, .js→.ts remapping, and index file fallback.
//! Delegates to [`soll_resolver::extension_probing`] for the actual
//! filesystem probing.

use std::path::Path;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::FileId;
use soll_resolver::extension_probing::{
    probe_extensions, probe_extensions_with_index, probe_extensions_with_index_parts,
    probe_extensions_with_set, probe_extensions_with_set_parts,
};
use soll_resolver::typescript::strip_vite_query;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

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

    /// Returns [`CacheScope::FileLocal`] because resolution depends only on
    /// `(from_file, specifier, file_set)` — no tsconfig, lockfiles, or topology.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        match self.probe(specifier, from_file, ctx) {
            SpecifierResolution::Unresolved => bundler_extension_match(specifier, from_file, ctx)
                .unwrap_or(SpecifierResolution::Unresolved),
            other => other,
        }
    }
}

const BUNDLER_EXTENSIONS: [&str; 3] = [".mjs", ".cjs", ".json"];

fn bundler_extension_match(
    specifier: &str,
    from_file: &Path,
    ctx: &mut ReducerContext<'_>,
) -> Option<SpecifierResolution> {
    let specifier = strip_vite_query(specifier);
    let base = resolve_relative_base(specifier, from_file)?;
    let files = ctx.file_set?;
    let found = BUNDLER_EXTENSIONS
        .iter()
        .map(|extension| format!("{base}{extension}"))
        .find(|candidate| files.contains(candidate))?;
    Some(SpecifierResolution::Resolved {
        file_id: FileId::new(ctx.interner.intern(&found)),
    })
}

impl ExtensionProbeReducer {
    fn probe(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        let specifier = strip_vite_query(specifier);
        // Only handle relative specifiers — delegate bare specifiers to other reducers.
        if !is_relative_specifier(specifier) {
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
}
