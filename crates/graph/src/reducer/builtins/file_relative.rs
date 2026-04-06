//! SpecifierReducer that resolves file-relative, fully-specified specifiers.
//!
//! Handles imports like `'./foo.ts'` from `src/bar.ts` → `src/foo.ts` by
//! joining the specifier with the importer's directory, then doing a single
//! file-set lookup. No extension probing — only exact file-set matches after
//! path resolution. Extensionless specifiers like `'./foo'` are delegated to
//! [`ExtensionProbeReducer`].

use std::path::Path;

use filescope_core::FileId;
use xxhash_rust::xxh64::xxh64;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// Resolves file-relative, fully-specified specifiers via path joining and file-set lookup.
///
/// Uses [`resolve_relative_base`] to join the specifier with the importer's
/// parent directory, then checks whether the resolved root-relative path exists
/// in the file set. Returns [`SpecifierResolution::Skip`] if the resolved path
/// is not found, allowing the next reducer (typically [`ExtensionProbeReducer`])
/// to try extension probing.
#[derive(Debug)]
pub struct FileRelativeReducer;

impl SpecifierReducer for FileRelativeReducer {
    fn name(&self) -> &str {
        "FileRelative"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if !is_relative_specifier(specifier) {
            return SpecifierResolution::Skip;
        }

        let Some(set) = ctx.file_set else {
            return SpecifierResolution::Skip;
        };

        let Some(resolved) = resolve_relative_base(specifier, from_file) else {
            return SpecifierResolution::Skip;
        };

        if set.contains(&resolved) {
            let file_id = FileId::new(ctx.interner.intern(&resolved));
            SpecifierResolution::Resolved { file_id }
        } else {
            SpecifierResolution::Skip
        }
    }

    /// Returns a fingerprint derived from the file-set cardinality.
    ///
    /// When files are added or removed, the cardinality changes and the
    /// fingerprint changes, invalidating all cached file-relative results.
    /// Returns `None` when no file_set is available.
    fn context_fingerprint(&self, ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        ctx.file_set.map(|set| {
            let cardinality = set.len() as u64;
            xxh64(&cardinality.to_le_bytes(), 0).to_le_bytes()
        })
    }
}
