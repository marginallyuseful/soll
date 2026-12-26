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
use std::sync::Arc;

use globset::GlobSet;

use super::resolve_utils::probe_script_target;
use super::vitest_config::build_glob_set;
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
    test_globs: Arc<TestGlobs>,
    has_projects: bool,
    scope_uncertain: bool,
}

#[derive(Debug)]
struct TestGlobs {
    include: GlobSet,
    exclude: GlobSet,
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
    vitest_dirs: Vec<String>,
    workspace_dirs: Vec<String>,
    cli_moves_the_run: bool,
}

impl VitestAliasCache {
    /// Returns `true` if no configs define any aliases.
    fn is_empty(&self) -> bool {
        self.configs.is_empty()
    }

    /// Finds the alias map for the closest vitest config to `file_path`.
    ///
    /// Walks up the directory hierarchy of `file_path` and returns the first
    /// config whose `config_dir` is a prefix of (or equal to) the file's
    /// parent directory. Falls back to root-level config if none match.
    fn find_aliases_for(&self, file_path: &str) -> Option<&AliasMap> {
        self.find_config_for(file_path).map(|cfg| &cfg.alias_map)
    }

    fn find_config_for(&self, file_path: &str) -> Option<&ConfigAliases> {
        if self.configs.len() == 1 {
            // Single config — skip directory walking.
            return Some(&self.configs[0]);
        }

        let mut dir = parent_dir(file_path);
        loop {
            if let Some(cfg) = self.configs.iter().find(|c| c.config_dir == dir) {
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

    fn runs_only_under_vitest(&self, file_path: &str, imports_vitest: bool) -> bool {
        if !imports_vitest || self.cli_moves_the_run {
            return false;
        }
        let Some(cfg) = self.find_config_for(file_path) else {
            return false;
        };
        if cfg.has_projects || cfg.scope_uncertain || !is_inside(file_path, &cfg.config_dir) {
            return false;
        }
        let governed_by_another_config = self
            .vitest_dirs
            .iter()
            .any(|dir| dir.len() > cfg.config_dir.len() && is_inside(file_path, dir))
            || self
                .workspace_dirs
                .iter()
                .any(|dir| is_inside(file_path, dir));
        if governed_by_another_config {
            return false;
        }
        let globs = &cfg.test_globs;
        !globs.exclude.is_match(file_path) && globs.include.is_match(file_path)
    }
}

fn is_inside(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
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

        if let Some(file_id) = probe_script_target(&rewritten, ctx) {
            return SpecifierResolution::Resolved { file_id };
        }

        SpecifierResolution::Skip
    }

    fn keeps_later_resolution(
        &self,
        _specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> bool {
        if ctx.reducer_cache.get::<VitestAliasCache>().is_none() {
            let built = build_alias_cache(ctx);
            ctx.reducer_cache.insert(built);
        }
        let from_rel = if from_file.is_absolute() {
            RootRelativePath::from_absolute(from_file, ctx.root)
                .map(|r| r.as_str().to_owned())
                .unwrap_or_default()
        } else {
            from_file.to_str().unwrap_or("").to_owned()
        };
        let imports_vitest = imports_vitest(&from_rel, ctx);
        ctx.reducer_cache
            .get::<VitestAliasCache>()
            .is_none_or(|cache| !cache.runs_only_under_vitest(&from_rel, imports_vitest))
    }
}

fn imports_vitest(file_path: &str, ctx: &ReducerContext<'_>) -> bool {
    ctx.interner
        .lookup(file_path)
        .and_then(|id| ctx.facts.get(FileId(id)))
        .is_some_and(|fact| {
            fact.parsed.imports.iter().any(|import| {
                let specifier = ctx.interner.resolve(import.specifier.0);
                specifier == "vitest" || specifier.starts_with("vitest/")
            })
        })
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
    let mut configs: Vec<ConfigAliases> = Vec::new();
    let mut vitest_dirs: Vec<String> = Vec::new();
    let mut workspace_dirs: Vec<String> = Vec::new();

    for (_fid, fact) in ctx.facts.iter() {
        if fact
            .annotations
            .get(&soll_facts::custom::vitest_config::VITEST_WORKSPACE)
            .is_some()
        {
            workspace_dirs.push(parent_dir(fact.path.as_str()).to_owned());
        }
        if let Some(config) = fact
            .annotations
            .get(&soll_facts::custom::vitest_config::VITEST_CONFIG)
        {
            vitest_dirs.push(parent_dir(fact.path.as_str()).to_owned());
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
                test_globs: Arc::new(TestGlobs {
                    include: build_glob_set(&config.include),
                    exclude: build_glob_set(&config.exclude),
                }),
                has_projects: !config.projects.is_empty(),
                scope_uncertain: config.scope_uncertain,
            });
        }
    }

    let cli_moves_the_run = !configs.is_empty() && package_scripts_move_the_run(ctx);

    VitestAliasCache {
        configs,
        vitest_dirs,
        workspace_dirs,
        cli_moves_the_run,
    }
}

const MOVING_OPTIONS: &[&str] = &["--root", "-r", "--dir", "--config", "-c"];

fn package_scripts_move_the_run(ctx: &ReducerContext<'_>) -> bool {
    let manifests: Vec<String> = match ctx.file_set {
        Some(files) => files
            .iter()
            .filter(|path| {
                (path.as_str() == "package.json" || path.ends_with("/package.json"))
                    && !path.split('/').any(|part| part == "node_modules")
            })
            .cloned()
            .collect(),
        None => vec!["package.json".to_owned()],
    };
    manifests.iter().any(|manifest| {
        ctx.vfs
            .read_to_string(&ctx.root.join(manifest))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|value| value.get("scripts").cloned())
            .and_then(|scripts| scripts.as_object().cloned())
            .is_some_and(|scripts| {
                soll_core::json::sorted_entries(&scripts)
                    .into_iter()
                    .filter_map(|(_, script)| script.as_str())
                    .any(script_moves_vitest)
            })
    })
}

fn script_moves_vitest(script: &str) -> bool {
    let words: Vec<&str> = script
        .split_whitespace()
        .map(|word| word.trim_matches(['"', '\'']))
        .collect();
    words
        .iter()
        .any(|word| *word == "vitest" || word.ends_with("/vitest"))
        && words.iter().any(|word| {
            MOVING_OPTIONS.iter().any(|option| {
                *word == *option
                    || word
                        .strip_prefix(option)
                        .is_some_and(|rest| rest.starts_with('='))
            })
        })
}
