//! SpecifierReducer that resolves file-relative, fully-specified specifiers.
//!
//! Handles imports like `'./foo.ts'` from `src/bar.ts` → `src/foo.ts` by
//! joining the specifier with the importer's directory, then doing a single
//! file-set lookup. No extension probing — only exact file-set matches after
//! path resolution. Extensionless specifiers like `'./foo'` are delegated to
//! [`ExtensionProbeReducer`].

use std::path::Path;

use super::resolve_utils::{is_relative_specifier, resolve_relative_base};
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
use soll_core::FileId;
use soll_resolver::typescript::strip_vite_query;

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

    /// Returns [`CacheScope::FileLocal`] because resolution depends only on
    /// `(from_file, specifier, file_set)` — no tsconfig, lockfiles, or topology.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::FileLocal
    }

    fn resolves_per_importing_file(&self, from_file: &Path) -> bool {
        is_stylesheet(from_file)
    }

    fn adds_edges_beside_any_resolution(&self) -> bool {
        true
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        match existing_target(specifier, from_file, ctx) {
            Some(file_id) => SpecifierResolution::Resolved { file_id },
            None => SpecifierResolution::Skip,
        }
    }

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        if !is_stylesheet(from_file) {
            return Vec::new();
        }
        existing_target(specifier, from_file, ctx)
            .into_iter()
            .collect()
    }
}

fn existing_target(
    specifier: &str,
    from_file: &Path,
    ctx: &mut ReducerContext<'_>,
) -> Option<FileId> {
    let specifier = strip_vite_query(specifier);
    let stylesheet_relative;
    let specifier = if is_stylesheet(from_file) && !is_relative_specifier(specifier) {
        stylesheet_relative = format!("./{specifier}");
        stylesheet_relative.as_str()
    } else {
        specifier
    };
    if !is_relative_specifier(specifier) {
        return None;
    }
    let set = ctx.file_set?;
    let resolved = resolve_relative_base(specifier, from_file)?;
    set.contains(&resolved)
        .then(|| FileId::new(ctx.interner.intern(&resolved)))
}

fn is_stylesheet(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "css")
}
