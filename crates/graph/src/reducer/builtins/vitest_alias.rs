//! SpecifierReducer that resolves import specifiers via Vitest alias configuration.
//!
//! Reads `"vitest_config"` annotations from the **facts map** (populated by
//! `VitestConfigCollector` before the pipeline runs) and rewrites matching
//! specifiers using [`AliasMap`] resolution. This reducer runs before
//! [`WorkspaceReducer`] so that Vitest aliases take precedence over the
//! workspace reducer's fallback-to-External classification.
//!
//! Aliases are scoped per-config: in a monorepo with multiple `vitest.config.*`
//! files, each file resolves aliases from its closest config (by directory
//! hierarchy). This mirrors the closest-config assignment in
//! [`VitestConfigReducer`](super::vitest_config::VitestConfigReducer).
//!
//! The compiled alias data is cached in the [`ReducerCache`] so subsequent
//! specifier resolutions skip the facts-map scan.
//!
//! [`WorkspaceReducer`]: super::workspace::WorkspaceReducer

use std::path::Path;

use crate::reducer::traits::SpecifierReducer;
use crate::reducer::types::{CacheScope, ReducerContext, SpecifierResolution};
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_resolver::alias::{AliasEntry as ResolverAliasEntry, AliasMap};

/// Per-config alias data: directory prefix and merged alias map.
///
/// `test.alias` entries come first so they take priority over `resolve.alias`
/// when both define the same pattern, because [`AliasMap::resolve`] returns
/// the first match.
#[derive(Debug, Clone)]
struct ConfigAliases {
    /// Parent directory of the vitest config file (root-relative, no trailing slash).
    /// Empty string means the project root.
    config_dir: String,
    /// Merged alias map: test.alias entries first, then resolve.alias entries.
    alias_map: AliasMap,
}

/// Pre-compiled alias data extracted from vitest config facts.
///
/// Cached in [`ReducerCache`] so the facts-map scan and alias compilation
/// happen once per pipeline build, not once per specifier.
#[derive(Debug, Clone)]
struct VitestAliasCache {
    /// Per-config alias maps, sorted by config_dir length descending so that
    /// closest-config lookup can stop at the first match when walking up.
    configs: Vec<ConfigAliases>,
    vite_configs: Vec<ConfigAliases>,
}

impl VitestAliasCache {
    /// Returns `true` if no configs define any aliases.
    fn is_empty(&self) -> bool {
        self.configs.is_empty() && self.vite_configs.is_empty()
    }

    /// Finds the alias map for the closest vitest config to `file_path`.
    ///
    /// Walks up the directory hierarchy of `file_path` and returns the first
    /// config whose `config_dir` is a prefix of (or equal to) the file's
    /// parent directory. Falls back to root-level config if none match.
    fn find_aliases_for(&self, file_path: &str) -> Option<&AliasMap> {
        if self.configs.len() == 1 {
            // Single config — skip directory walking.
            return Some(&self.configs[0].alias_map);
        }

        find_enclosing(&self.configs, file_path).map(|cfg| &cfg.alias_map)
    }
}

/// Finds the closest config whose directory contains `file_path`.
fn find_enclosing<'a>(configs: &'a [ConfigAliases], file_path: &str) -> Option<&'a ConfigAliases> {
    let mut dir = parent_dir(file_path);
    loop {
        if let Some(cfg) = configs.iter().find(|c| c.config_dir == dir) {
            return Some(cfg);
        }
        match dir.rfind('/') {
            Some(pos) => dir = &dir[..pos],
            None => {
                if dir.is_empty() {
                    return None;
                }
                dir = "";
            }
        }
    }
}

/// Resolves import specifiers through Vitest alias configuration.
///
/// Reads vitest config facts directly from the facts map (available in phase 1)
/// to extract alias entries. For each specifier, finds the closest vitest config
/// to the importing file and applies that config's aliases. Rewrites matching
/// specifiers and resolves them to known files via extension probing.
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

    /// Attempts to resolve `specifier` through the Vitest alias map for `from_file`.
    ///
    /// Lazily builds the alias cache from the facts map on first call.
    /// Finds the closest vitest config to `from_file` and applies its aliases.
    /// If the alias rewrites the specifier to a path that corresponds to a
    /// known file (via extension probing), returns [`SpecifierResolution::Resolved`].
    /// Otherwise returns [`SpecifierResolution::Skip`].
    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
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

        if cache.is_empty() {
            ctx.reducer_cache.insert(cache);
            return SpecifierResolution::Skip;
        }

        // Convert from_file to a root-relative path for closest-config lookup.
        let from_rel = if from_file.is_absolute() {
            RootRelativePath::from_absolute(from_file, ctx.root)
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default()
        } else {
            from_file.to_str().unwrap_or("").to_owned()
        };

        // Find the closest config's alias map for this file.
        let alias_map = match cache.find_aliases_for(&from_rel) {
            Some(map) => map.clone(),
            None => {
                ctx.reducer_cache.insert(cache);
                return SpecifierResolution::Skip;
            }
        };

        // Attempt alias resolution.
        let rewritten = match alias_map.resolve(specifier) {
            Some(rewritten) => rewritten,
            None => {
                ctx.reducer_cache.insert(cache);
                return SpecifierResolution::Skip;
            }
        };

        // Persist the cache before attempting resolution.
        ctx.reducer_cache.insert(cache);

        match probe_alias_target(&rewritten, ctx) {
            Some(file_id) => SpecifierResolution::Resolved { file_id },
            None => SpecifierResolution::Skip,
        }
    }

    fn adds_edges_beside_any_resolution(&self) -> bool {
        true
    }

    fn extra_resolutions(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> Vec<FileId> {
        if is_relative_specifier(specifier) {
            return Vec::new();
        }
        let cache = ctx
            .reducer_cache
            .get::<VitestAliasCache>()
            .cloned()
            .unwrap_or_else(|| build_alias_cache(ctx));
        let from_rel = root_relative(from_file, ctx);
        let groups: Vec<(String, Vec<String>, bool)> =
            [(&cache.configs, false), (&cache.vite_configs, true)]
                .into_iter()
                .filter_map(|(configs, reads_literal_path)| {
                    let config_dir = find_enclosing(configs, &from_rel)?.config_dir.clone();
                    let rewrites = configs
                        .iter()
                        .filter(|config| config.config_dir == config_dir)
                        .filter_map(|config| config.alias_map.resolve(specifier))
                        .collect();
                    Some((config_dir, rewrites, reads_literal_path))
                })
                .collect();
        ctx.reducer_cache.insert(cache);

        for (config_dir, rewrites, reads_literal_path) in groups {
            let mut found: Vec<FileId> = rewrites
                .iter()
                .filter_map(|rewritten| {
                    resolve_rewritten(rewritten, &from_rel, &config_dir, reads_literal_path, ctx)
                })
                .collect();
            if !found.is_empty() {
                found.sort_by_key(|file_id| file_id.resolve(ctx.interner).to_owned());
                found.dedup();
                return found;
            }
        }
        Vec::new()
    }
}

fn is_relative_specifier(specifier: &str) -> bool {
    specifier.starts_with("./") || specifier.starts_with("../") || specifier == "."
}

fn root_relative(from_file: &Path, ctx: &ReducerContext<'_>) -> String {
    if from_file.is_absolute() {
        RootRelativePath::from_absolute(from_file, ctx.root)
            .map(|r| r.as_str().to_owned())
            .unwrap_or_default()
    } else {
        from_file.to_str().unwrap_or("").to_owned()
    }
}

fn resolve_rewritten(
    rewritten: &str,
    from_rel: &str,
    config_dir: &str,
    reads_literal_path: bool,
    ctx: &mut ReducerContext<'_>,
) -> Option<FileId> {
    if !is_relative(rewritten) {
        return if reads_literal_path {
            probe_alias_target(rewritten, ctx)
        } else {
            None
        };
    }
    [parent_dir(from_rel), config_dir]
        .into_iter()
        .find_map(|dir| probe_alias_target(&join_relative(dir, rewritten)?, ctx))
}

fn is_relative(path: &str) -> bool {
    path.starts_with("./") || path.starts_with("../") || path == "." || path == ".."
}

fn join_relative(dir: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in dir.split('/').chain(relative.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

fn probe_alias_target(rewritten: &str, ctx: &mut ReducerContext<'_>) -> Option<FileId> {
    if let Some(id) = ctx.interner.lookup(rewritten) {
        let file_id = FileId(id);
        if ctx.graph.node(file_id).is_some() {
            return Some(file_id);
        }
    }

    let abs_candidate = ctx.root.join(rewritten);
    if let Some(idx) = ctx.extension_index {
        if let Some(probed) =
            soll_resolver::extension_probing::probe_extensions_with_index(rewritten, idx)
        {
            return Some(FileId::new(ctx.interner.intern(probed)));
        }
    } else if let Some(set) = ctx.file_set {
        if let Some(probed) =
            soll_resolver::extension_probing::probe_extensions_with_set(rewritten, set)
        {
            return Some(FileId::new(ctx.interner.intern(&probed)));
        }
    } else if let Some(resolved_path) =
        soll_resolver::extension_probing::probe_extensions(&abs_candidate, ctx.vfs)
    {
        if let Some(rel) = RootRelativePath::from_absolute(&resolved_path, ctx.root) {
            return Some(FileId::from_root_relative(&rel, ctx.interner));
        }
    }

    None
}

/// Returns the parent directory of a root-relative path.
///
/// For `"packages/ui/src/Button.ts"` returns `"packages/ui/src"`.
/// For `"vitest.config.ts"` returns `""` (empty = root).
fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(pos) => &path[..pos],
        None => "",
    }
}

/// Build the alias cache by scanning the facts map for vitest_config annotations.
///
/// Extracts alias entries from each vitest config and builds per-config
/// [`AliasMap`]s. Test aliases come first (higher priority) followed by
/// resolve aliases. Configs without any aliases are excluded.
fn build_alias_cache(ctx: &ReducerContext<'_>) -> VitestAliasCache {
    VitestAliasCache {
        configs: collect_configs(ctx, &soll_facts::custom::vitest_config::VITEST_CONFIG),
        vite_configs: collect_configs(ctx, &soll_facts::custom::vitest_config::VITE_CONFIG_ALIASES),
    }
}

fn collect_configs(
    ctx: &ReducerContext<'_>,
    key: &soll_core::AnnotationKey<soll_vitest_config::VitestConfig>,
) -> Vec<ConfigAliases> {
    let mut configs: Vec<ConfigAliases> = Vec::new();

    for (_fid, fact) in ctx.facts.iter() {
        if let Some(config) = fact.annotations.get(key) {
            if config.test_aliases.is_empty() && config.resolve_aliases.is_empty() {
                continue;
            }

            let config_dir = parent_dir(fact.path.as_str()).to_owned();

            // Build merged alias map: test.alias first, then resolve.alias.
            let mut entries =
                Vec::with_capacity(config.test_aliases.len() + config.resolve_aliases.len());
            for e in &config.test_aliases {
                entries.push(ResolverAliasEntry {
                    find: e.find.clone(),
                    replacement: e.replacement.clone(),
                });
            }
            for e in &config.resolve_aliases {
                entries.push(ResolverAliasEntry {
                    find: e.find.clone(),
                    replacement: e.replacement.clone(),
                });
            }

            configs.push(ConfigAliases {
                config_dir,
                alias_map: AliasMap { entries },
            });
        }
    }

    configs
}
