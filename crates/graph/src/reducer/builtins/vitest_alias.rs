//! SpecifierReducer that resolves import specifiers via Vitest alias configuration.
//!
//! Reads `"vitest_aliases"` annotations from graph nodes (written by
//! [`VitestConfigReducer`]) and rewrites matching specifiers using
//! [`AliasMap`] resolution. This reducer runs before [`TsconfigPathsReducer`]
//! so that Vitest-level aliases take precedence over tsconfig paths.
//!
//! [`VitestConfigReducer`]: super::vitest_config::VitestConfigReducer
//! [`TsconfigPathsReducer`]: super::tsconfig_paths::TsconfigPathsReducer

use std::path::Path;

use soll_core::FileId;
use soll_resolver::alias::AliasMap;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Resolves import specifiers through Vitest alias configuration.
///
/// When a graph node carries a `"vitest_aliases"` annotation (placed by
/// [`VitestConfigReducer`](super::vitest_config::VitestConfigReducer) during
/// graph reduction), this reducer deserializes the annotation as an [`AliasMap`]
/// and attempts to rewrite the specifier. If the rewritten specifier matches
/// a known file in the graph, the specifier is resolved; otherwise it is skipped
/// so downstream reducers (e.g. tsconfig paths) can attempt resolution.
///
/// The annotation contains the merged alias set appropriate for the file:
/// - **Test files**: `test.alias` entries first, then `resolve.alias` entries.
/// - **Non-test files**: `resolve.alias` entries only.
/// - **Files outside any Vitest config scope**: no annotation (reducer skips).
///
/// This ordering ensures that `test.alias` overrides `resolve.alias` when both
/// define the same prefix, because [`AliasMap::resolve`] returns the first match.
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

    /// Attempts to resolve `specifier` through the Vitest alias map for `from_file`.
    ///
    /// Looks up the graph node for `from_file`, reads the `"vitest_aliases"`
    /// annotation, and calls [`AliasMap::resolve`]. If the alias rewrites the
    /// specifier to a path that corresponds to a known graph node, returns
    /// [`SpecifierResolution::Resolved`]. Otherwise returns
    /// [`SpecifierResolution::Skip`] so downstream reducers can try.
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Derive the FileId for the importing file.
        let from_str = from_file.to_str().unwrap_or("");
        let from_id = FileId::new(ctx.interner.intern(from_str));

        // Look up the graph node for this file and read the vitest_aliases annotation.
        let alias_map: AliasMap = match ctx.graph.node(from_id) {
            Some(node) => match node.annotations.get("vitest_aliases") {
                Some(map) => map,
                None => return SpecifierResolution::Skip,
            },
            None => return SpecifierResolution::Skip,
        };

        // Attempt alias resolution.
        let rewritten = match alias_map.resolve(specifier) {
            Some(rewritten) => rewritten,
            None => return SpecifierResolution::Skip,
        };

        // Try to resolve the rewritten specifier to a known graph node.
        let rewritten_id = FileId::new(ctx.interner.intern(&rewritten));
        if ctx.graph.node(rewritten_id).is_some() {
            return SpecifierResolution::Resolved {
                file_id: rewritten_id,
            };
        }

        // The rewritten specifier did not match a known node directly.
        // Try extension probing if available.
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
        }

        // No direct resolution found — skip so other reducers can try.
        SpecifierResolution::Skip
    }
}
