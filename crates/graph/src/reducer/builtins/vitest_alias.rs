//! SpecifierReducer that resolves import specifiers via Vitest alias configuration.
//!
//! Reads `"vitest_config"` annotations from the **facts map** (populated by
//! `VitestConfigCollector` before the pipeline runs) and rewrites matching
//! specifiers using [`AliasMap`] resolution. This reducer runs before
//! [`WorkspaceReducer`] so that Vitest aliases take precedence over the
//! workspace reducer's fallback-to-External classification.
//!
//! On the first build, alias maps are derived directly from the facts map.
//! The compiled alias data is cached in the [`ReducerCache`] so subsequent
//! specifier resolutions skip the facts-map scan.
//!
//! [`WorkspaceReducer`]: super::workspace::WorkspaceReducer

use std::path::Path;

use rustc_hash::FxHashMap;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::alias::{AliasEntry as ResolverAliasEntry, AliasMap};
use soll_vitest_config::types::VitestConfig;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Pre-compiled alias data extracted from vitest config facts.
///
/// Cached in [`ReducerCache`] so the facts-map scan and alias compilation
/// happen once per pipeline build, not once per specifier.
#[derive(Debug, Clone)]
struct VitestAliasCache {
    /// Merged alias map combining all vitest configs' resolve.alias and
    /// test.alias entries. In a monorepo with multiple configs, all alias
    /// entries are merged (closest-config scoping is handled by the
    /// GraphReducer's annotation step for incremental builds).
    alias_map: AliasMap,
}

/// Resolves import specifiers through Vitest alias configuration.
///
/// Reads vitest config facts directly from the facts map (available in phase 1)
/// to extract alias entries. Rewrites matching specifiers and resolves them to
/// known files via extension probing. Specifiers that don't match any alias or
/// whose rewritten form doesn't correspond to a known file are skipped so
/// downstream reducers (WorkspaceReducer, TsconfigPaths) can attempt resolution.
///
/// Positioned before [`WorkspaceReducer`](super::workspace::WorkspaceReducer)
/// in the pipeline so that `@app/utils` is resolved via aliases before the
/// workspace reducer would classify it as an external package.
#[derive(Debug)]
pub struct VitestAliasReducer;

impl SpecifierReducer for VitestAliasReducer {
    /// Returns the human-readable name of this reducer for timing output.
    fn name(&self) -> &str {
        "VitestAlias"
    }

    /// Alias resolution depends on the Vitest config topology (which configs
    /// exist and what aliases they define), not on individual source file
    /// contents. Cached results are invalidated when the topology changes.
    fn cache_scope(&self) -> CacheScope {
        CacheScope::TopologyDependent
    }

    /// Attempts to resolve `specifier` through the Vitest alias map.
    ///
    /// Lazily builds the alias cache from the facts map on first call.
    /// If the alias rewrites the specifier to a path that corresponds to a
    /// known graph node or file (via extension probing), returns
    /// [`SpecifierResolution::Resolved`]. Otherwise returns
    /// [`SpecifierResolution::Skip`] so downstream reducers can try.
    fn resolve_specifier(
        &self,
        specifier: &str,
        _from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Skip relative specifiers — aliases only apply to bare specifiers.
        if specifier.starts_with("./") || specifier.starts_with("../") || specifier == "." {
            return SpecifierResolution::Skip;
        }

        // Lazily build or retrieve the alias cache from the ReducerCache.
        let cache = ctx
            .reducer_cache
            .get::<VitestAliasCache>()
            .cloned()
            .unwrap_or_else(|| build_alias_cache(ctx));

        if cache.alias_map.is_empty() {
            ctx.reducer_cache.insert(cache);
            return SpecifierResolution::Skip;
        }

        // Attempt alias resolution.
        let rewritten = match cache.alias_map.resolve(specifier) {
            Some(rewritten) => rewritten,
            None => {
                ctx.reducer_cache.insert(cache);
                return SpecifierResolution::Skip;
            }
        };

        // Persist the cache before attempting resolution (which borrows ctx mutably).
        ctx.reducer_cache.insert(cache);

        // Try to resolve the rewritten specifier to a known file.
        // First: direct lookup by exact path.
        if let Some(id) = ctx.interner.lookup(&rewritten) {
            let file_id = FileId(id);
            if ctx.graph.node(file_id).is_some() {
                return SpecifierResolution::Resolved { file_id };
            }
        }

        // Extension probing: try index, file_set, then VFS (same cascade as
        // TsconfigPathsReducer) so alias resolution works in all pipeline modes.
        let abs_candidate = ctx.root.join(&rewritten);
        if let Some(idx) = ctx.extension_index {
            if let Some(probed) =
                soll_resolver::extension_probing::probe_extensions_with_index(&rewritten, idx)
            {
                let probed_id = FileId::new(ctx.interner.intern(probed));
                return SpecifierResolution::Resolved { file_id: probed_id };
            }
        } else if let Some(set) = ctx.file_set {
            if let Some(probed) =
                soll_resolver::extension_probing::probe_extensions_with_set(&rewritten, set)
            {
                let probed_id = FileId::new(ctx.interner.intern(&probed));
                return SpecifierResolution::Resolved { file_id: probed_id };
            }
        } else if let Some(resolved_path) =
            soll_resolver::extension_probing::probe_extensions(&abs_candidate, ctx.vfs)
        {
            if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
                let file_id = FileId::from_root_relative(&rel, ctx.interner);
                return SpecifierResolution::Resolved { file_id };
            }
        }

        // No resolution found — skip so other reducers can try.
        SpecifierResolution::Skip
    }
}

/// Build the alias cache by scanning the facts map for vitest_config annotations.
///
/// Extracts all resolve.alias and test.alias entries from every vitest config
/// in the project and merges them into a single [`AliasMap`]. Test aliases
/// come first (higher priority) followed by resolve aliases.
fn build_alias_cache(ctx: &ReducerContext<'_>) -> VitestAliasCache {
    let mut all_entries: Vec<ResolverAliasEntry> = Vec::new();
    // Track seen find patterns to avoid duplicates when multiple configs
    // define the same alias.
    let mut seen: FxHashMap<String, bool> = FxHashMap::default();

    // First pass: collect test.alias entries (higher priority).
    for (_fid, fact) in ctx.facts.iter() {
        if let Some(config) = fact.annotations.get::<VitestConfig>("vitest_config") {
            for entry in &config.test_aliases {
                if !seen.contains_key(&entry.find) {
                    seen.insert(entry.find.clone(), true);
                    all_entries.push(ResolverAliasEntry {
                        find: entry.find.clone(),
                        replacement: entry.replacement.clone(),
                    });
                }
            }
        }
    }

    // Second pass: collect resolve.alias entries (lower priority).
    for (_fid, fact) in ctx.facts.iter() {
        if let Some(config) = fact.annotations.get::<VitestConfig>("vitest_config") {
            for entry in &config.resolve_aliases {
                if !seen.contains_key(&entry.find) {
                    seen.insert(entry.find.clone(), true);
                    all_entries.push(ResolverAliasEntry {
                        find: entry.find.clone(),
                        replacement: entry.replacement.clone(),
                    });
                }
            }
        }
    }

    VitestAliasCache {
        alias_map: AliasMap {
            entries: all_entries,
        },
    }
}
