//! SpecifierReducer that resolves fully-specified `./` specifiers.
//!
//! A `./` specifier is relative to the importing file, never to the
//! repository root.

use std::path::Path;

use soll_core::FileId;

use super::resolve_utils::resolve_relative_base;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves fully-specified `./` specifiers via a file-set lookup.
///
/// Only handles specifiers starting with `./`. Joins the specifier with the
/// folder of the importing file and checks the file set. Skips for bare
/// specifiers, `../` relative specifiers, or when no file set is available.
#[derive(Debug)]
pub struct ExactMatchReducer;

impl SpecifierReducer for ExactMatchReducer {
    fn name(&self) -> &str {
        "ExactMatch"
    }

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
