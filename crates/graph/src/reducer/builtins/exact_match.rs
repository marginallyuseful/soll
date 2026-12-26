//! SpecifierReducer that resolves fully-specified `./` specifiers.
//!
//! The simplest possible reducer: joins a `./` specifier with the folder of
//! the importing file and checks whether the result exists in the file set.
//! No extension probing. A `./` specifier is relative to the importing file
//! only, as in node and tsc, never to the repository root.
//!
//! This is the always-on core reducer in the pipeline, handling the ideal
//! case where imports are fully specified.

use std::path::Path;

use soll_core::FileId;

use super::resolve_utils::resolve_relative_base;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves fully-specified `./` specifiers via a single file-set lookup.
///
/// Only handles specifiers starting with `./`. Joins the specifier with the
/// folder of the importing file and checks the file set. A file at the
/// repository root does not match a `./` specifier of a file in another
/// folder. Skips for bare specifiers, `../` relative specifiers, or when no
/// file set is available.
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
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        if !specifier.starts_with("./") {
            return SpecifierResolution::Skip;
        }

        // Need a file set for exact-match lookup.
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
}
