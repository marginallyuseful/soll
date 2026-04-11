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
use filescope_resolver::extension_probing::{
    probe_extensions, probe_extensions_with_index, probe_extensions_with_set,
};
use filescope_resolver::tsconfig::TsconfigStore;

use super::resolve_utils::is_relative_specifier;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves bare specifiers through tsconfig `paths` alias patterns.
///
/// Skips relative specifiers (those are handled by FileRelative/ExtensionProbe).
/// For bare specifiers, discovers the nearest tsconfig.json via [`TsconfigStore`],
/// matches against `compilerOptions.paths` patterns, and probes each candidate
/// path with TypeScript extension probing.
///
/// The store caches parsed tsconfig.json files by directory, so repeated
/// lookups from sibling files are O(1). The store is persisted in the
/// [`ReducerCache`](crate::reducer::cache::ReducerCache) across incremental
/// rebuilds so parsed tsconfig files survive pipeline re-creation in watch mode.
pub struct TsconfigPathsReducer;

impl std::fmt::Debug for TsconfigPathsReducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TsconfigPathsReducer").finish()
    }
}

impl TsconfigPathsReducer {
    /// Creates a new reducer. The tsconfig cache lives in the [`ReducerCache`],
    /// not on the reducer itself, so it survives across incremental rebuilds.
    pub fn new() -> Self {
        Self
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

    /// Tsconfig `paths` alias resolution depends on tsconfig.json files in the
    /// workspace tree, not on individual source file contents. Results are safe
    /// to reuse across source-only changes and must only be discarded when the
    /// topology invalidation key changes (which covers tsconfig.json edits via
    /// the file-set + content-hash key).
    fn cache_scope(&self) -> CacheScope {
        CacheScope::TopologyDependent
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

        // Retrieve the cached TsconfigStore from the ReducerCache, or create a fresh
        // one. We must clone out of the cache so we can later re-insert the updated
        // store without holding a shared reference across the mutable borrow.
        let store = ctx
            .reducer_cache
            .get::<TsconfigStore>()
            .cloned()
            .unwrap_or_default();

        // Look up the nearest tsconfig.json for this source file.
        let result = if let Some(tsconfig) = store.paths_for_file(&abs_from, ctx.vfs) {
            // Try to match the specifier against tsconfig paths patterns.
            let candidates = tsconfig.resolve_candidates(specifier);
            if candidates.is_empty() {
                SpecifierResolution::Skip
            } else {
                // Probe each candidate with extension probing, preferring
                // the O(1) extension index / file set over VFS stat calls.
                let mut resolved = SpecifierResolution::Skip;
                for candidate in &candidates {
                    if let Some(rel) = RootRelativePath::from_absolute(candidate, ctx.root) {
                        let rel_str = rel.as_str();
                        let found = if let Some(idx) = ctx.extension_index {
                            probe_extensions_with_index(rel_str, idx)
                                .map(|s| FileId::new(ctx.interner.intern(s)))
                        } else if let Some(set) = ctx.file_set {
                            probe_extensions_with_set(rel_str, set)
                                .map(|s| FileId::new(ctx.interner.intern(&s)))
                        } else {
                            probe_extensions(candidate, ctx.vfs).and_then(|p| {
                                RootRelativePath::from_absolute(&p, ctx.root)
                                    .map(|r| FileId::from_root_relative(&r, ctx.interner))
                            })
                        };
                        if let Some(file_id) = found {
                            resolved = SpecifierResolution::Resolved { file_id };
                            break;
                        }
                    } else if let Some(resolved_path) = probe_extensions(candidate, ctx.vfs) {
                        if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root)
                        {
                            let file_id = FileId::from_root_relative(&rel, ctx.interner);
                            resolved = SpecifierResolution::Resolved { file_id };
                            break;
                        }
                    }
                }
                resolved
            }
        } else {
            SpecifierResolution::Skip
        };

        // Persist the updated store (now containing any newly parsed tsconfig.json
        // entries) back into the ReducerCache for the next specifier resolution or
        // incremental rebuild.
        ctx.reducer_cache.insert(store);

        result
    }
}
