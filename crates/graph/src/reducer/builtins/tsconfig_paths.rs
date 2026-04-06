//! SpecifierReducer that resolves bare specifiers via tsconfig `paths` aliases.
//!
//! Wraps the existing [`TsconfigStore`] from `filescope_resolver` into a
//! [`SpecifierReducer`]. For each bare specifier (non-relative), looks up
//! the nearest tsconfig.json's `paths` configuration, generates candidate
//! paths, and probes them with extension probing via the VFS.
//!
//! Gated behind the `tsconfig_paths` provision in [`FilescopeConfig`].

use std::path::Path;

use filescope_core::path::RootRelativePath;
use filescope_core::FileId;
use filescope_resolver::extension_probing::probe_extensions;
use filescope_resolver::tsconfig::TsconfigStore;

use super::resolve_utils::is_relative_specifier;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{ReducerContext, SpecifierResolution};

/// Resolves bare specifiers through tsconfig `paths` alias patterns.
///
/// Skips relative specifiers (those are handled by FileRelative/ExtensionProbe).
/// For bare specifiers, discovers the nearest tsconfig.json via [`TsconfigStore`],
/// matches against `compilerOptions.paths` patterns, and probes each candidate
/// path with TypeScript extension probing.
///
/// The store caches parsed tsconfig.json files by directory, so repeated
/// lookups from sibling files are O(1).
pub struct TsconfigPathsReducer {
    /// Cached tsconfig.json store shared across all specifier resolutions.
    store: TsconfigStore,
}

impl std::fmt::Debug for TsconfigPathsReducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsconfigPathsReducer").finish()
    }
}

impl TsconfigPathsReducer {
    /// Creates a new reducer with an empty tsconfig cache.
    pub fn new() -> Self {
        Self {
            store: TsconfigStore::new(),
        }
    }
}

impl Default for TsconfigPathsReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for TsconfigPathsReducer {
    fn name(&self) -> &str {
        "TsconfigPaths"
    }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle bare specifiers — relative specifiers are for other reducers.
        if is_relative_specifier(specifier) {
            return SpecifierResolution::Skip;
        }

        // Need an absolute path for tsconfig discovery.
        let abs_from = if from_file.is_absolute() {
            from_file.to_path_buf()
        } else {
            ctx.root.join(from_file)
        };

        // Look up the nearest tsconfig.json for this source file.
        let Some(tsconfig) = self.store.paths_for_file(&abs_from, ctx.vfs) else {
            return SpecifierResolution::Skip;
        };

        // Try to match the specifier against tsconfig paths patterns.
        let candidates = tsconfig.resolve_candidates(specifier);
        if candidates.is_empty() {
            return SpecifierResolution::Skip;
        }

        // Probe each candidate with extension probing.
        for candidate in &candidates {
            if let Some(resolved) = probe_extensions(candidate, ctx.vfs) {
                if let Some(rel) = RootRelativePath::from_absolute(&resolved, ctx.root) {
                    let file_id = FileId::from_root_relative(&rel, ctx.interner);
                    return SpecifierResolution::Resolved { file_id };
                }
            }
        }

        SpecifierResolution::Skip
    }
}
