//! SpecifierReducer that resolves `#`-prefixed specifiers via `package.json` `imports`.
//!
//! Walks up from the importing file's directory to find the nearest parent
//! `package.json` with an `imports` field, then resolves the specifier through
//! it. Type-only conditions (`"types"`) are preferred; the general resolution
//! is used as a fallback.
//!
//! Results are cached per directory in the [`ReducerCache`] so repeated lookups
//! from sibling files are O(1). The cache survives across incremental rebuilds
//! in watch mode.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::extension_probing::{
    probe_extensions, probe_extensions_with_index, probe_extensions_with_set,
};
use soll_resolver::types::PackageJson;

use super::resolve_utils::probe_script_target;
use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};

/// Cache of parsed `package.json` files keyed by their parent directory.
///
/// Each directory maps to `Some(pkg)` when a valid `package.json` was found
/// and parsed, or `None` when the directory was checked but contained no
/// `package.json` (negative cache to avoid repeated filesystem probes).
type PackageJsonCache = HashMap<PathBuf, Option<Arc<PackageJson>>>;

/// Strips a leading `./` prefix from a resolved import path.
///
/// `package.json` `imports` values typically start with `./` to denote
/// package-relative paths. This helper strips that prefix so the remainder
/// can be joined with the package directory to form an absolute path.
fn strip_dot_slash(entry: &str) -> &str {
    entry.strip_prefix("./").unwrap_or(entry)
}

/// Resolves `#`-prefixed subpath import specifiers through the nearest parent
/// `package.json`'s `imports` field.
///
/// Node.js subpath imports allow packages to declare internal aliases that are
/// scoped to the package boundary. This reducer reproduces that resolution so
/// the import graph captures the real file targets of `#`-prefixed specifiers.
///
/// # Resolution algorithm
///
/// 1. Skip specifiers that don't start with `#` or start with `#/` (the
///    latter is not a valid subpath import per the Node.js spec).
/// 2. Walk up from the importing file's directory, checking each directory
///    for a `package.json`.
/// 3. On the first `package.json` found (regardless of whether it has an
///    `imports` field): try `resolve_import_types_only`, then `resolve_import`.
/// 4. If a match is found, strip the `./` prefix, join with the package
///    directory, make root-relative, and probe extensions.
/// 5. Return `Resolved` on hit, `Unresolved` on miss. Never returns `Skip`
///    for `#` specifiers because they are exclusively scoped to the `imports`
///    field — no other reducer should attempt them.
pub struct PackageImportsReducer;

impl std::fmt::Debug for PackageImportsReducer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageImportsReducer").finish()
    }
}

impl PackageImportsReducer {
    /// Creates a new reducer. The package.json cache lives in the
    /// [`ReducerCache`], not on the reducer itself, so it survives across
    /// incremental rebuilds.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PackageImportsReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpecifierReducer for PackageImportsReducer {
    fn name(&self) -> &str {
        "PackageImports"
    }

    /// Package.json `imports` resolution depends on `package.json` files in the
    /// workspace tree, not on individual source file contents. Results are safe
    /// to reuse across source-only changes and must only be discarded when the
    /// topology invalidation key changes (which covers `package.json` edits via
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
        // Only handle #-prefixed specifiers. Relative and bare specifiers are
        // for other reducers.
        if !specifier.starts_with('#') || specifier.starts_with("#/") {
            return SpecifierResolution::Skip;
        }

        // Build an absolute path for directory-walking.
        let abs_from = if from_file.is_absolute() {
            from_file.to_path_buf()
        } else {
            ctx.root.join(from_file)
        };

        // Retrieve the cached PackageJsonCache from the ReducerCache, or create
        // a fresh one. We clone out of the cache so we can re-insert the updated
        // map without holding a shared reference across the mutable borrow.
        let mut pkg_cache: PackageJsonCache = ctx
            .reducer_cache
            .get::<PackageJsonCache>()
            .cloned()
            .unwrap_or_default();

        let result = self.resolve_with_cache(specifier, &abs_from, ctx, &mut pkg_cache);

        // Persist the updated cache back into the ReducerCache.
        ctx.reducer_cache.insert(pkg_cache);

        result
    }
}

impl PackageImportsReducer {
    /// Core resolution logic, factored out so the cache clone/insert stays in
    /// `resolve_specifier` and this method can borrow `ctx` freely.
    fn resolve_with_cache(
        &self,
        specifier: &str,
        abs_from: &Path,
        ctx: &mut ReducerContext<'_>,
        pkg_cache: &mut PackageJsonCache,
    ) -> SpecifierResolution {
        // Walk up from the importing file's directory to find the nearest
        // package.json, per the Node.js resolution algorithm.
        let mut dir = abs_from.parent();
        while let Some(d) = dir {
            // Stop walking once we leave the workspace root.
            if !d.starts_with(ctx.root) && d != ctx.root {
                break;
            }

            // Check the cache first.
            if let Some(cached) = pkg_cache.get(d) {
                if let Some(pkg) = cached {
                    return self.try_resolve(specifier, d, pkg, ctx);
                }
                // Cached negative — no package.json here. Per Node.js spec,
                // we keep walking up to find the nearest enclosing package.json.
                dir = d.parent();
                continue;
            }

            let pkg_path = d.join("package.json");
            if ctx.vfs.is_file(&pkg_path) {
                match PackageJson::from_path(&pkg_path, ctx.vfs) {
                    Ok(pkg) => {
                        let pkg = Arc::new(pkg);
                        pkg_cache.insert(d.to_path_buf(), Some(Arc::clone(&pkg)));
                        // Stop at first package.json per Node.js spec —
                        // imports are scoped to the nearest enclosing package.
                        return self.try_resolve(specifier, d, &pkg, ctx);
                    }
                    Err(_) => {
                        // Malformed package.json — treat as if it doesn't exist
                        // for imports resolution but still stop walking (per spec,
                        // the nearest package.json defines the package boundary).
                        pkg_cache.insert(d.to_path_buf(), None);
                        break;
                    }
                }
            } else {
                // No package.json in this directory — cache negative and keep walking.
                pkg_cache.insert(d.to_path_buf(), None);
            }

            dir = d.parent();
        }

        // No package.json found anywhere in the ancestor chain.
        SpecifierResolution::Unresolved
    }

    /// Attempts to resolve a specifier against a parsed `package.json`'s
    /// `imports` field. Returns `Resolved` on hit, `Unresolved` on miss.
    fn try_resolve(
        &self,
        specifier: &str,
        pkg_dir: &Path,
        pkg: &PackageJson,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // If this package.json has no imports field, the specifier cannot
        // be resolved here.
        if pkg.imports.is_none() {
            return SpecifierResolution::Unresolved;
        }

        // Prefer types-only resolution, then fall back to general resolution.
        let matched = pkg
            .resolve_import_types_only(specifier)
            .or_else(|| pkg.resolve_import(specifier));

        let Some(raw_target) = matched else {
            return SpecifierResolution::Unresolved;
        };

        // Strip the `./` prefix and join with the package directory.
        let clean = strip_dot_slash(&raw_target);
        let candidate = pkg_dir.join(clean);

        // Make root-relative and probe extensions.
        if let Some(rel) = RootRelativePath::from_absolute(&candidate, ctx.root) {
            let rel_str = rel.as_str();
            let found = if let Some(idx) = ctx.extension_index {
                probe_extensions_with_index(rel_str, idx)
                    .map(|s| FileId::new(ctx.interner.intern(s)))
            } else if let Some(set) = ctx.file_set {
                probe_extensions_with_set(rel_str, set)
                    .map(|s| FileId::new(ctx.interner.intern(&s)))
            } else {
                probe_extensions(&candidate, ctx.vfs).and_then(|p| {
                    RootRelativePath::from_absolute(&p, ctx.root)
                        .map(|r| FileId::from_root_relative(&r, ctx.interner))
                })
            };
            if let Some(file_id) = found {
                return SpecifierResolution::Resolved { file_id };
            }
        } else if let Some(resolved_path) = probe_extensions(&candidate, ctx.vfs) {
            if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
                let file_id = FileId::from_root_relative(&rel, ctx.interner);
                return SpecifierResolution::Resolved { file_id };
            }
        }

        if let Some(rel) = RootRelativePath::from_absolute(&candidate, ctx.root) {
            if let Some(file_id) = probe_script_target(rel.as_str(), ctx) {
                return SpecifierResolution::Resolved { file_id };
            }
        }

        SpecifierResolution::Unresolved
    }
}
