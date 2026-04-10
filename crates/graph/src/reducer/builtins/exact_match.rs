//! SpecifierReducer that resolves root-relative, fully-specified specifiers.
//!
//! The simplest possible reducer: strips the `./` prefix from a specifier
//! and checks whether the result exists in the file set. No path arithmetic,
//! no extension probing, no directory-relative joining. The specifier *is*
//! the root-relative path.
//!
//! This is the always-on core reducer in the pipeline, handling the ideal
//! case where imports use root-relative, fully-specified paths.

use std::path::Path;

use filescope_core::FileId;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves root-relative, fully-specified specifiers via a single file-set lookup.
///
/// Only handles specifiers starting with `./` (root-relative convention).
/// Strips the `./` prefix and checks the file set. No directory-relative
/// joining — the specifier is already the root-relative path. Skips for
/// bare specifiers, `../` relative specifiers, or when no file set is available.
#[derive(Debug)]
pub struct ExactMatchReducer;

impl SpecifierReducer for ExactMatchReducer {
    fn name(&self) -> &str {
        "ExactMatch"
    }

    /// Returns [`CacheScope::FileLocal`] because resolution depends only on
    /// `(from_file, specifier, file_set)` — no tsconfig, lockfiles, or topology.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle root-relative specifiers starting with `./`.
        // `../` specifiers require directory-relative joining and are handled
        // by FileRelativeReducer or ExtensionProbeReducer.
        if !specifier.starts_with("./") {
            return SpecifierResolution::Skip;
        }

        // Need a file set for exact-match lookup.
        let Some(set) = ctx.file_set else {
            return SpecifierResolution::Skip;
        };

        // Strip `./` prefix to get root-relative path.
        let root_relative = &specifier[2..];

        if set.contains(root_relative) {
            let file_id = FileId::new(ctx.interner.intern(root_relative));
            SpecifierResolution::Resolved { file_id }
        } else {
            SpecifierResolution::Skip
        }
    }
}
