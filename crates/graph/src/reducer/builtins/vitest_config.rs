//! GraphReducer that wires Vitest configuration files into the import graph.
//!
//! Reads `"vitest_config"` annotations from the facts map (placed there by
//! `VitestConfigCollector`), resolves file references (setup files, global setup,
//! environment packages, reporters, etc.), creates test -> config edges so that
//! a config change invalidates all associated tests, and adds external package
//! edges for bare-specifier dependencies (e.g. `jsdom`, `happy-dom`).
//!
//! # Pipeline position
//!
//! Registered as an always-on [`GraphReducer`] in [`compose_pipeline`] between
//! specifier resolution and enrichment. It runs after all specifier reducers
//! have resolved import edges and before enrichment reducers attach metadata.
//!
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use std::path::PathBuf;
use std::sync::Arc;

use globset::{Glob, GlobSet, GlobSetBuilder};
use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::{AnnotationKey, Diagnostic, ErrorCode, FileId, TypeTag};
use soll_facts::custom::vitest_config::{VITEST_ALIASES_NAME, VITEST_CONFIG, VITEST_WORKSPACE};
use soll_facts::custom::vitest_in_source::{VITEST_ENVIRONMENT, VITEST_IN_SOURCE};
use soll_resolver::alias::{AliasEntry as ResolverAliasEntry, AliasMap};
use soll_vitest_config::types::{
    ConfigFileRef, ConfigOption, SkipReason, VitestConfig, VitestWorkspace, OPEN_INCLUDE,
};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// Typed annotation key for the per-file [`AliasMap`] written by this reducer.
///
/// Test files receive a merged alias map (test aliases first, then resolve
/// aliases); non-test files receive resolve aliases only. The
/// [`VitestAliasReducer`] reads this annotation during specifier resolution.
pub const VITEST_ALIASES: AnnotationKey<AliasMap> =
    AnnotationKey::new(VITEST_ALIASES_NAME, TypeTag::VitestAliases);

/// GraphReducer that wires Vitest configuration into the import graph.
///
/// When the facts map contains files with a `"vitest_config"` annotation (placed
/// by `VitestConfigCollector`), this reducer:
///
/// 1. Adds an external edge from each config file to the `"vitest"` package.
/// 2. Resolves file refs (setupFiles, globalSetup, reporters, etc.) to graph
///    edges or external package edges.
/// 3. Maps environment specifiers to their package names.
/// 4. Compiles `include` / `exclude` and assigns test files to their closest
///    config via test -> config edges.
/// 5. Handles in-source testing via `vitest_in_source` annotations + `includeSource` globs.
/// 6. Handles per-file environment directives via `vitest_environment` annotations.
/// 7. Handles benchmark and typecheck globs with the same pattern.
///
/// When no `"vitest_config"` annotations exist, the reducer is a no-op.
#[derive(Debug)]
pub struct VitestConfigReducer;

impl VitestConfigReducer {
    /// Creates a new `VitestConfigReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for VitestConfigReducer {
    /// Returns a new `VitestConfigReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for VitestConfigReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "VitestConfig"
    }

    /// Apply Vitest configuration reduction to the graph.
    ///
    /// Scans for `"vitest_config"` and `"vitest_workspace"` annotations,
    /// resolves file refs, compiles test matchers, and creates test -> config
    /// edges. For workspaces: expands project globs, resolves directories to
    /// config files, creates workspace -> project config edges, and treats
    /// inline configs as standalone. Also handles in-source testing, per-file
    /// environment directives, and benchmark/typecheck globs.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Find config nodes — collect (file_id, config_path, VitestConfig).
        let mut configs: Vec<(FileId, String, VitestConfig)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let config: VitestConfig = fact.annotations.get(&VITEST_CONFIG)?;
                let path_str = fact.path.as_str().to_owned();
                Some((fact.file_id, path_str, config))
            })
            .collect();

        // Step 1b: Find workspace nodes and expand project references.
        let workspaces: Vec<(FileId, String, VitestWorkspace)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let ws: VitestWorkspace = fact.annotations.get(&VITEST_WORKSPACE)?;
                let path_str = fact.path.as_str().to_owned();
                Some((fact.file_id, path_str, ws))
            })
            .collect();

        let mut workspace_edges: Vec<FileEdge> = Vec::new();

        // Build a reference to the file set for glob expansion.
        let empty_file_set = FxHashSet::default();
        let file_set = ctx.file_set.unwrap_or(&empty_file_set);

        for (ws_id, ws_path, ws) in &workspaces {
            let ws_dir = parent_dir(ws_path);

            // Expand project globs against the file set.
            let matched_paths = expand_workspace_globs(&ws.project_globs, file_set);

            // Deduplicate matched directories.
            let mut matched_dirs: Vec<String> = Vec::new();
            for path in &matched_paths {
                let dir = if path.contains('/') {
                    parent_dir(path)
                } else {
                    path.clone()
                };
                if !matched_dirs.contains(&dir) {
                    matched_dirs.push(dir);
                }
            }

            // For each matched directory, look for a vitest.config.* file.
            for dir in &matched_dirs {
                if let Some(config_path) = find_config_in_dir(dir, file_set) {
                    let config_file_id = FileId::new(ctx.interner.intern(&config_path));

                    // Ensure the node exists in the graph.
                    if ctx.graph.node(config_file_id).is_none() {
                        ctx.graph.add_node(FileNode {
                            file_id: config_file_id,
                            path: soll_core::path::RootRelativePath::new(config_path),
                            annotations: soll_core::annotations::Annotations::new(),
                        });
                    }

                    // Create workspace -> project config edge.
                    workspace_edges.push(FileEdge {
                        from: *ws_id,
                        to: config_file_id,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                        raw_specifier: None,
                    });
                }
            }

            // For inline projects: add them to the configs list with the
            // workspace's directory as config_dir. The workspace file itself
            // acts as the config node for inline projects.
            for inline_config in &ws.inline_projects {
                configs.push((*ws_id, ws_path.clone(), inline_config.clone()));
            }

            // If inline projects exist but no project globs matched, we still
            // want the workspace to be treated as a config node. Ensure the
            // workspace path is used as the config_dir for the inline project.
            let _ = &ws_dir;
        }

        // Apply workspace -> project config edges.
        for edge in workspace_edges {
            ctx.graph.add_edge(edge);
        }

        let mut configs = expand_projects(configs);

        if configs.is_empty() {
            return;
        }

        read_imported_layers(ctx, &mut configs, file_set);

        // Step 2: Process each config node — resolve file refs and environment edges.
        let mut edges_to_add: Vec<FileEdge> = Vec::new();
        let mut external_edges: Vec<(FileId, String)> = Vec::new();

        for (config_id, config_path, config) in &configs {
            let config_dir = parent_dir(config_path);

            // 2a: Add vitest package edge.
            external_edges.push((*config_id, "vitest".to_owned()));

            // 2b: Resolve file refs.
            for file_ref in &config.file_refs {
                resolve_file_ref(
                    *config_id,
                    &config_dir,
                    file_ref,
                    ctx,
                    &mut edges_to_add,
                    &mut external_edges,
                );
            }
            if let Some(package_dir) = package_root_above(&config_dir, file_set) {
                for file_ref in &config.file_refs {
                    if file_ref.option == ConfigOption::Environment
                        || matches!(file_ref.option, ConfigOption::ImportedConfig { .. })
                    {
                        continue;
                    }
                    let candidate = resolve_relative_path(&package_dir, &file_ref.specifier);
                    if file_set.contains(&candidate) {
                        let target = FileId::new(ctx.interner.intern(&candidate));
                        if ctx.graph.node(target).is_none() {
                            ctx.graph.add_node(FileNode {
                                file_id: target,
                                path: soll_core::path::RootRelativePath::new(candidate),
                                annotations: soll_core::annotations::Annotations::new(),
                            });
                        }
                        edges_to_add.push(resolved_edge(*config_id, target));
                    }
                }
            }
        }

        // Apply collected edges.
        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
        for (file_id, pkg_name) in &external_edges {
            ctx.graph.add_file_to_external_edge(*file_id, pkg_name);
        }

        // Step 3: Compile test matchers and assign tests to configs.
        let mut glob_sets = GlobSetMemo::default();
        let compiled_configs: Vec<CompiledConfig> = configs
            .iter()
            .map(|(config_id, config_path, config)| {
                let resolve_alias_map = build_alias_map(&config.resolve_aliases);
                let test_alias_map =
                    build_merged_alias_map(&config.test_aliases, &config.resolve_aliases);
                let has_aliases =
                    !config.resolve_aliases.is_empty() || !config.test_aliases.is_empty();
                CompiledConfig {
                    config_id: *config_id,
                    config_dir: parent_dir(config_path),
                    include: glob_sets.get(&without_open(&config.include)),
                    open_include: glob_sets.get(&only_open(&config.include)),
                    open_only: is_open_only(config),
                    exclude: glob_sets.get(&config.exclude),
                    include_source: glob_sets.get(&config.include_source),
                    has_include_source: !config.include_source.is_empty(),
                    benchmark_include: glob_sets.get(&config.benchmark_include),
                    benchmark_exclude: glob_sets.get(&config.benchmark_exclude),
                    has_benchmark: !config.benchmark_include.is_empty(),
                    typecheck_include: glob_sets.get(&config.typecheck_include),
                    typecheck_exclude: glob_sets.get(&config.typecheck_exclude),
                    has_typecheck: !config.typecheck_include.is_empty(),
                    resolve_alias_map,
                    test_alias_map,
                    has_aliases,
                }
            })
            .collect();

        // Collect all file nodes and their paths (avoid borrowing graph while mutating).
        let all_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes_by_path()
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        // Collect facts annotations needed for in-source and per-file environment.
        // We read from facts rather than graph nodes because annotations are on facts.
        let in_source_flags: Vec<(FileId, String, bool)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let has_in_source: bool = fact.annotations.get(&VITEST_IN_SOURCE).unwrap_or(false);
                if has_in_source {
                    Some((fact.file_id, fact.path.as_str().to_owned(), true))
                } else {
                    None
                }
            })
            .collect();

        let per_file_envs: Vec<(FileId, String)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let env: String = fact.annotations.get(&VITEST_ENVIRONMENT)?;
                Some((fact.file_id, env))
            })
            .collect();

        let plain_indices: Vec<usize> = (0..compiled_configs.len())
            .filter(|&i| !compiled_configs[i].open_only)
            .collect();
        let mut open_dir_index: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for i in (0..compiled_configs.len()).filter(|&i| compiled_configs[i].open_only) {
            open_dir_index
                .entry(compiled_configs[i].config_dir.as_str())
                .or_default()
                .push(i);
        }

        // Pre-build directory → config indices for O(1) lookups.
        let mut config_dir_index: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        let package_dirs: Vec<Option<String>> = compiled_configs
            .iter()
            .map(|c| package_root_above(&c.config_dir, file_set))
            .collect();
        for &i in &plain_indices {
            config_dir_index
                .entry(compiled_configs[i].config_dir.as_str())
                .or_default()
                .push(i);
        }
        let mut package_dir_index: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for &i in &plain_indices {
            if let Some(dir) = &package_dirs[i] {
                package_dir_index.entry(dir.as_str()).or_default().push(i);
            }
        }

        // Pre-build config ID set for O(1) skip check.
        let config_ids: FxHashSet<FileId> = compiled_configs.iter().map(|c| c.config_id).collect();
        let plain_ids: FxHashSet<FileId> = plain_indices
            .iter()
            .map(|&i| compiled_configs[i].config_id)
            .collect();

        let candidates_of = Candidates {
            single_config: plain_ids.len() == 1,
            all_config_indices: &plain_indices,
            config_dir_index: &config_dir_index,
            package_dir_index: &package_dir_index,
            open_dir_index: &open_dir_index,
        };

        let mut linked: FxHashSet<(FileId, FileId)> = FxHashSet::default();
        let mut test_edges: Vec<FileEdge> = Vec::new();
        let mut env_external_edges: Vec<(FileId, String)> = Vec::new();

        // Step 4: Assign test files to the closest configs via include/exclude patterns.
        for (file_id, file_path) in &all_nodes {
            // Skip config files themselves.
            if config_ids.contains(file_id) {
                continue;
            }

            let candidates = candidates_of.for_file(file_path);

            for &idx in &candidates {
                let cfg = &compiled_configs[idx];
                let matches_test = cfg.matches_test(file_path);
                let matches_benchmark = cfg.has_benchmark
                    && matches_in_config(
                        file_path,
                        &cfg.config_dir,
                        &cfg.benchmark_include,
                        &cfg.benchmark_exclude,
                    );
                let matches_typecheck = cfg.has_typecheck
                    && matches_in_config(
                        file_path,
                        &cfg.config_dir,
                        &cfg.typecheck_include,
                        &cfg.typecheck_exclude,
                    );

                if (matches_test || matches_benchmark || matches_typecheck)
                    && linked.insert((*file_id, cfg.config_id))
                {
                    test_edges.push(resolved_edge(*file_id, cfg.config_id));
                }
            }
        }

        // Step 5: In-source testing — files with vitest_in_source annotation
        // that match a config's includeSource globs get a test -> config edge.
        for (file_id, file_path, _) in &in_source_flags {
            // Skip config files.
            if config_ids.contains(file_id) {
                continue;
            }

            let candidates = candidates_of.for_file(file_path);

            for &idx in &candidates {
                let cfg = &compiled_configs[idx];
                if cfg.has_include_source
                    && cfg.include_source.is_match(file_path)
                    && linked.insert((*file_id, cfg.config_id))
                {
                    test_edges.push(resolved_edge(*file_id, cfg.config_id));
                }
            }
        }

        // Step 6: Per-file environment directives.
        // Files with vitest_environment annotations get an external edge to the
        // mapped environment package.
        for (file_id, env_name) in &per_file_envs {
            if let Some(pkg) = map_environment(env_name) {
                env_external_edges.push((*file_id, pkg));
            }
        }

        // Step 7: Write vitest_aliases annotations on graph nodes.
        //
        // Collect test file IDs from the edges we're about to add, then for
        // each file in the graph that has a closest config with aliases, write
        // the appropriate AliasMap annotation. Test files get the merged
        // test_alias_map (test.alias first, resolve.alias second); non-test
        // files get the resolve_alias_map only.
        //
        // These annotations are read by VitestAliasReducer during specifier
        // resolution. The reducer also reads vitest_config facts directly for
        // the first-build case (before graph annotations exist).
        let any_aliases = compiled_configs.iter().any(|c| c.has_aliases);
        if any_aliases {
            let test_file_ids: FxHashSet<FileId> = test_edges.iter().map(|e| e.from).collect();

            // Collect (file_id, is_test, config_index) for alias annotation writing.
            let mut alias_assignments: Vec<(FileId, bool, usize)> = Vec::new();

            for (file_id, file_path) in &all_nodes {
                // Skip config files themselves.
                if config_ids.contains(file_id) {
                    continue;
                }

                let candidates = candidates_of.for_file(file_path);

                let with_aliases = candidates
                    .iter()
                    .copied()
                    .filter(|&idx| compiled_configs[idx].has_aliases);
                let including = with_aliases.clone().find(|&idx| {
                    let cfg = &compiled_configs[idx];
                    matches_include_exclude(file_path, &cfg.include, &cfg.exclude)
                        || cfg.matches_open(file_path)
                });
                if let Some(idx) = including.or_else(|| with_aliases.clone().next()) {
                    let is_test = test_file_ids.contains(file_id);
                    alias_assignments.push((*file_id, is_test, idx));
                }
            }

            // Write annotations (separate loop to avoid borrowing conflicts).
            for (file_id, is_test, cfg_idx) in alias_assignments {
                let cfg = &compiled_configs[cfg_idx];
                let alias_map = if is_test {
                    &cfg.test_alias_map
                } else {
                    &cfg.resolve_alias_map
                };
                if let Some(node) = ctx.graph.node_mut(file_id) {
                    node.annotations.set(&VITEST_ALIASES, alias_map);
                }
            }
        }

        // Apply test edges.
        for edge in test_edges {
            ctx.graph.add_edge(edge);
        }

        // Apply per-file environment external edges.
        for (file_id, pkg_name) in &env_external_edges {
            ctx.graph.add_file_to_external_edge(*file_id, pkg_name);
        }
    }
}

/// Compiled config info for test matching.
///
/// Holds pre-built `GlobSet`s for include/exclude patterns so that glob compilation
/// happens once per config rather than once per file. Also tracks benchmark and
/// typecheck glob sets for their respective file matching.
struct CompiledConfig {
    /// FileId of the vitest config file.
    config_id: FileId,
    /// Parent directory of the config file (root-relative, no trailing slash).
    config_dir: String,
    /// Pre-compiled glob set built from `include` patterns.
    include: Arc<GlobSet>,
    open_include: Arc<GlobSet>,
    open_only: bool,
    /// Pre-compiled glob set built from `exclude` patterns.
    exclude: Arc<GlobSet>,
    /// Pre-compiled glob set built from `includeSource` patterns.
    include_source: Arc<GlobSet>,
    /// Whether the config has any includeSource patterns.
    has_include_source: bool,
    /// Pre-compiled glob set built from `benchmark.include` patterns.
    benchmark_include: Arc<GlobSet>,
    /// Pre-compiled glob set built from `benchmark.exclude` patterns.
    benchmark_exclude: Arc<GlobSet>,
    /// Whether the config has any benchmark include patterns.
    has_benchmark: bool,
    /// Pre-compiled glob set built from `typecheck.include` patterns.
    typecheck_include: Arc<GlobSet>,
    /// Pre-compiled glob set built from `typecheck.exclude` patterns.
    typecheck_exclude: Arc<GlobSet>,
    /// Whether the config has any typecheck include patterns.
    has_typecheck: bool,
    /// Pre-built `AliasMap` for resolve.alias entries only (used for non-test files).
    resolve_alias_map: AliasMap,
    /// Pre-built `AliasMap` with test.alias entries first, then resolve.alias entries
    /// (used for test files). test.alias entries have higher priority because
    /// [`AliasMap::resolve`] returns the first match.
    test_alias_map: AliasMap,
    /// Whether this config has any alias entries (either resolve or test).
    has_aliases: bool,
}

impl CompiledConfig {
    fn matches_test(&self, file_path: &str) -> bool {
        matches_in_config(file_path, &self.config_dir, &self.include, &self.exclude)
            || self.matches_open(file_path)
    }

    fn matches_open(&self, file_path: &str) -> bool {
        if self.open_include.is_empty() || !is_below(file_path, &self.config_dir) {
            return false;
        }
        let relative = file_path
            .strip_prefix(self.config_dir.as_str())
            .map_or(file_path, |rest| rest.trim_start_matches('/'));
        matches_include_exclude(relative, &self.open_include, &self.exclude)
            && !self.exclude.is_match(file_path)
    }
}

/// Resolve a single file reference from a Vitest config.
///
/// Relative specifiers (starting with `./` or `../`) are resolved relative to
/// the config directory. Environment specifiers are mapped to their external
/// package names. All other bare specifiers are added as external package edges.
fn resolve_file_ref(
    config_id: FileId,
    config_dir: &str,
    file_ref: &ConfigFileRef,
    ctx: &mut ReducerContext<'_>,
    edges: &mut Vec<FileEdge>,
    external_edges: &mut Vec<(FileId, String)>,
) {
    let specifier = &file_ref.specifier;

    if matches!(file_ref.option, ConfigOption::ImportedConfig { .. }) {
        return;
    }

    // Handle environment specifiers with special mapping.
    if file_ref.option == ConfigOption::Environment {
        if let Some(pkg) = map_environment(specifier) {
            external_edges.push((config_id, pkg));
        }
        return;
    }

    if is_relative(specifier) {
        // Resolve relative to config directory.
        let resolved = resolve_relative_path(config_dir, specifier);
        let resolved_id = FileId::new(ctx.interner.intern(&resolved));

        // Check if node exists; if not, create one.
        if ctx.graph.node(resolved_id).is_none() {
            ctx.graph.add_node(FileNode {
                file_id: resolved_id,
                path: soll_core::path::RootRelativePath::new(resolved),
                annotations: soll_core::annotations::Annotations::new(),
            });
        }

        edges.push(FileEdge {
            from: config_id,
            to: resolved_id,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    } else {
        // Bare specifier -> external edge.
        external_edges.push((config_id, specifier.to_owned()));
    }
}

const IMPORTED_CONFIG_DEPTH: usize = 4;

fn read_imported_layers(
    ctx: &mut ReducerContext<'_>,
    configs: &mut [(FileId, String, VitestConfig)],
    file_set: &FxHashSet<String>,
) {
    let mut linked: FxHashSet<(FileId, String)> = FxHashSet::default();
    let mut reported: FxHashSet<(String, String)> = FxHashSet::default();
    for (config_id, config_path, config) in configs.iter_mut() {
        let mut pending: Vec<(FileId, ConfigFileRef, usize)> = config
            .file_refs
            .iter()
            .filter(|file_ref| matches!(file_ref.option, ConfigOption::ImportedConfig { .. }))
            .map(|file_ref| (*config_id, file_ref.clone(), 0))
            .collect();
        while let Some((from, layer_ref, depth)) = pending.pop() {
            let ConfigOption::ImportedConfig { export } = &layer_ref.option else {
                continue;
            };
            let Some(target) = imported_module(ctx, from, &layer_ref.specifier) else {
                continue;
            };
            let Some(path) = ctx.graph.node(target).map(|n| n.path.as_str().to_owned()) else {
                continue;
            };
            let Ok(text) = ctx.vfs.read_to_string(&ctx.root.join(&path)) else {
                continue;
            };
            let Some(layer) = soll_vitest_config::parse_imported_module(&text, &path, export)
            else {
                continue;
            };
            for skipped in &layer.skipped {
                if reported.insert((path.clone(), skipped.option.clone())) {
                    ctx.diagnostics.push(
                        Diagnostic::new(
                            ErrorCode::ParseError,
                            format!(
                                "vitest config key '{}' could not be statically analyzed: {:?}",
                                skipped.option, skipped.reason
                            ),
                        )
                        .with_file(path.clone()),
                    );
                }
            }
            for pattern in layer.include {
                if !config.include.contains(&pattern) {
                    config.include.push(pattern);
                }
            }
            let module_dir = parent_dir(&path);
            let config_dir = parent_dir(config_path);
            for file_ref in layer.file_refs {
                if matches!(file_ref.option, ConfigOption::ImportedConfig { .. }) {
                    if depth + 1 < IMPORTED_CONFIG_DEPTH {
                        pending.push((target, file_ref, depth + 1));
                    }
                    continue;
                }
                if file_ref.option == ConfigOption::Environment {
                    if let Some(pkg) = map_environment(&file_ref.specifier) {
                        ctx.graph.add_file_to_external_edge(*config_id, &pkg);
                    }
                } else if is_relative(&file_ref.specifier) {
                    for base in [&module_dir, &config_dir] {
                        let candidate = resolve_relative_path(base, &file_ref.specifier);
                        if file_set.contains(&candidate)
                            && linked.insert((*config_id, candidate.clone()))
                        {
                            let to = FileId::new(ctx.interner.intern(&candidate));
                            if ctx.graph.node(to).is_none() {
                                ctx.graph.add_node(FileNode {
                                    file_id: to,
                                    path: soll_core::path::RootRelativePath::new(candidate),
                                    annotations: soll_core::annotations::Annotations::new(),
                                });
                            }
                            ctx.graph.add_edge(resolved_edge(*config_id, to));
                        }
                    }
                } else {
                    ctx.graph
                        .add_file_to_external_edge(*config_id, &file_ref.specifier);
                }
            }
        }
    }
}

fn imported_module(ctx: &ReducerContext<'_>, from: FileId, specifier: &str) -> Option<FileId> {
    ctx.graph
        .imports(from)
        .find(|edge| {
            edge.kind != EdgeKind::Unresolved
                && edge
                    .raw_specifier
                    .is_some_and(|raw| raw.resolve(ctx.interner) == specifier)
        })
        .map(|edge| edge.to)
}

/// Maps a Vitest environment name to its external package name.
///
/// Vitest ships with a built-in Node.js environment, so `"node"` produces no
/// external dependency. The three well-known environments (`jsdom`, `happy-dom`,
/// `edge-runtime`) map directly to their npm package names (with `edge-runtime`
/// mapping to `@edge-runtime/vm`). Any other name is assumed to be a custom
/// environment and maps to `vitest-environment-{name}`.
///
/// Returns `None` when the environment is `"node"` (built-in, no package needed).
fn map_environment(env: &str) -> Option<String> {
    match env {
        "node" => None,
        "jsdom" => Some("jsdom".to_owned()),
        "happy-dom" => Some("happy-dom".to_owned()),
        "edge-runtime" => Some("@edge-runtime/vm".to_owned()),
        other => Some(format!("vitest-environment-{other}")),
    }
}

/// Returns the parent directory of a root-relative path.
///
/// For `"packages/ui/vitest.config.ts"` returns `"packages/ui"`.
/// For `"vitest.config.ts"` returns `""` (empty = root).
fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(pos) => path[..pos].to_owned(),
        None => String::new(),
    }
}

fn package_root_above(config_dir: &str, file_set: &FxHashSet<String>) -> Option<String> {
    if file_set.contains(&join_dir(config_dir, "package.json")) {
        return None;
    }
    let mut dir = config_dir.to_owned();
    while !dir.is_empty() {
        dir = parent_dir(&dir);
        if file_set.contains(&join_dir(&dir, "package.json")) {
            return Some(dir);
        }
    }
    None
}

fn join_dir(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_owned()
    } else {
        format!("{dir}/{name}")
    }
}

/// Returns `true` if the specifier starts with `./` or `../`.
fn is_relative(specifier: &str) -> bool {
    specifier.starts_with("./") || specifier.starts_with("../")
}

/// Resolve a relative specifier against a config directory.
///
/// For config dir `"packages/ui"` and specifier `"./setup.ts"`, returns
/// `"packages/ui/setup.ts"`. Handles `../` by walking up path segments.
fn resolve_relative_path(config_dir: &str, specifier: &str) -> String {
    let base = if config_dir.is_empty() {
        PathBuf::new()
    } else {
        PathBuf::from(config_dir)
    };
    let joined = base.join(specifier);

    // Normalize by walking components.
    let mut segments: Vec<&str> = Vec::new();
    for component in joined.components() {
        match component {
            std::path::Component::Normal(s) => {
                if let Some(s) = s.to_str() {
                    segments.push(s);
                }
            }
            std::path::Component::ParentDir => {
                segments.pop();
            }
            std::path::Component::CurDir => {}
            _ => {}
        }
    }

    segments.join("/")
}

struct Candidates<'a> {
    single_config: bool,
    all_config_indices: &'a [usize],
    config_dir_index: &'a FxHashMap<&'a str, Vec<usize>>,
    package_dir_index: &'a FxHashMap<&'a str, Vec<usize>>,
    open_dir_index: &'a FxHashMap<&'a str, Vec<usize>>,
}

impl Candidates<'_> {
    fn for_file(&self, file_path: &str) -> Vec<usize> {
        let mut candidates = candidate_configs(
            file_path,
            self.single_config,
            self.all_config_indices,
            self.config_dir_index,
            self.package_dir_index,
        );
        let mut open = self.open_above(file_path);
        open.sort_unstable();
        for idx in open {
            if !candidates.contains(&idx) {
                candidates.push(idx);
            }
        }
        candidates
    }

    fn open_above(&self, file_path: &str) -> Vec<usize> {
        let mut found: Vec<usize> = Vec::new();
        let mut dir = file_path.rfind('/').map_or("", |end| &file_path[..end]);
        loop {
            if let Some(indices) = self.open_dir_index.get(dir) {
                found.extend_from_slice(indices);
            }
            if dir.is_empty() {
                return found;
            }
            dir = dir.rfind('/').map_or("", |end| &dir[..end]);
        }
    }
}

fn is_below(file_path: &str, dir: &str) -> bool {
    dir.is_empty()
        || file_path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn without_open(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .filter(|pattern| pattern.as_str() != OPEN_INCLUDE)
        .cloned()
        .collect()
}

fn only_open(patterns: &[String]) -> Vec<String> {
    patterns
        .iter()
        .filter(|pattern| pattern.as_str() == OPEN_INCLUDE)
        .cloned()
        .collect()
}

fn is_open_only(config: &VitestConfig) -> bool {
    config
        .skipped
        .iter()
        .any(|key| key.option == "default" && key.reason == SkipReason::OpenPattern)
}

/// Find the closest configs to a file by walking up directory segments.
///
/// Uses a pre-built `config_dir_index` for O(1) directory lookups instead
/// of scanning all configs per directory level.
fn candidate_configs(
    file_path: &str,
    single_config: bool,
    all_config_indices: &[usize],
    config_dir_index: &FxHashMap<&str, Vec<usize>>,
    package_dir_index: &FxHashMap<&str, Vec<usize>>,
) -> Vec<usize> {
    if single_config {
        return all_config_indices.to_vec();
    }
    let mut candidates = find_closest_configs(file_path, config_dir_index)
        .unwrap_or(&[])
        .to_vec();
    for &idx in find_closest_configs(file_path, package_dir_index).unwrap_or(&[]) {
        if !candidates.contains(&idx) {
            candidates.push(idx);
        }
    }
    candidates
}

fn find_closest_configs<'a>(
    file_path: &str,
    config_dir_index: &'a FxHashMap<&str, Vec<usize>>,
) -> Option<&'a [usize]> {
    let mut end = file_path.rfind('/').unwrap_or(0);
    loop {
        let dir = if end == 0 { "" } else { &file_path[..end] };
        if let Some(indices) = config_dir_index.get(dir) {
            return Some(indices);
        }
        if dir.is_empty() {
            return None;
        }
        end = dir.rfind('/').unwrap_or(0);
    }
}

fn resolved_edge(from: FileId, to: FileId) -> FileEdge {
    FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    }
}

fn expand_projects(
    configs: Vec<(FileId, String, VitestConfig)>,
) -> Vec<(FileId, String, VitestConfig)> {
    let mut expanded = Vec::with_capacity(configs.len());
    for (config_id, config_path, config) in configs {
        push_with_projects(config_id, &config_path, config, &mut expanded);
    }
    expanded
}

fn push_with_projects(
    config_id: FileId,
    config_path: &str,
    mut config: VitestConfig,
    out: &mut Vec<(FileId, String, VitestConfig)>,
) {
    let projects = std::mem::take(&mut config.projects);
    if !projects.is_empty() {
        config.include.clear();
    }
    out.push((config_id, config_path.to_owned(), config));
    for project in projects {
        push_with_projects(config_id, config_path, project, out);
    }
}

fn expand_optional_groups(pattern: &str) -> Vec<String> {
    let Some(start) = pattern.find("?(") else {
        return vec![pattern.to_owned()];
    };
    let after_open = &pattern[start + 2..];
    let Some(end) = matching_close_paren(after_open) else {
        return vec![pattern.to_owned()];
    };
    let head = &pattern[..start];
    let tails = expand_optional_groups(&after_open[end + 1..]);
    let choices: Vec<String> = std::iter::once(String::new())
        .chain(
            split_top_level_alternatives(&after_open[..end])
                .into_iter()
                .flat_map(expand_optional_groups),
        )
        .collect();

    let mut variants = Vec::new();
    for choice in &choices {
        for tail in &tails {
            variants.push(format!("{head}{choice}{tail}"));
        }
    }
    variants
}

fn matching_close_paren(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(index),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn split_top_level_alternatives(group: &str) -> Vec<&str> {
    let mut alternatives = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, ch) in group.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                alternatives.push(&group[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    alternatives.push(&group[start..]);
    alternatives
}

#[derive(Default)]
struct GlobSetMemo {
    sets: FxHashMap<Vec<String>, Arc<GlobSet>>,
}

impl GlobSetMemo {
    fn get(&mut self, patterns: &[String]) -> Arc<GlobSet> {
        if let Some(set) = self.sets.get(patterns) {
            return Arc::clone(set);
        }
        let set = Arc::new(build_glob_set(patterns));
        self.sets.insert(patterns.to_vec(), Arc::clone(&set));
        set
    }
}

/// Build a `GlobSet` from a slice of glob pattern strings.
///
/// Compiles each pattern into a `globset::Glob` and combines them into a
/// single `GlobSet` for efficient multi-pattern matching. Patterns that fail
/// to compile are silently skipped (invalid patterns should not crash the
/// reducer — they simply never match).
fn build_glob_set(patterns: &[String]) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        for variant in expand_optional_groups(pattern) {
            if let Ok(glob) = Glob::new(&variant) {
                builder.add(glob);
            }
        }
    }
    builder.build().unwrap_or_else(|_| {
        GlobSetBuilder::new()
            .build()
            .expect("empty GlobSet should always build")
    })
}

/// Check whether a file path matches an include `GlobSet` and is not excluded.
///
/// A file matches if:
/// 1. The `include` `GlobSet` matches the file path.
/// 2. The `exclude` `GlobSet` does NOT match the file path.
///
/// Vitest uses glob patterns for both include and exclude, so we use `GlobSet`
/// matching for both (unlike Jest which uses substring matching for ignore).
fn matches_include_exclude(file_path: &str, include: &GlobSet, exclude: &GlobSet) -> bool {
    if exclude.is_match(file_path) {
        return false;
    }
    include.is_match(file_path)
}

fn matches_in_config(
    file_path: &str,
    config_dir: &str,
    include: &GlobSet,
    exclude: &GlobSet,
) -> bool {
    if matches_include_exclude(file_path, include, exclude) {
        return true;
    }
    file_path
        .strip_prefix(config_dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|relative| matches_include_exclude(relative, include, exclude))
}

/// Expand workspace project globs against the known file set.
///
/// Each glob in `globs` is compiled and matched against every path in the
/// file set. Returns the list of matching paths (directories or files that
/// matched at least one glob), in path order. Invalid glob patterns are
/// silently skipped.
fn expand_workspace_globs(globs: &[String], file_set: &FxHashSet<String>) -> Vec<String> {
    let glob_set = build_glob_set(globs);
    if glob_set.is_empty() {
        return Vec::new();
    }
    let mut results: Vec<String> = file_set
        .iter()
        .filter(|path| glob_set.is_match(path.as_str()))
        .cloned()
        .collect();
    results.sort_unstable();
    results
}

/// Converts Vitest config alias entries to a resolver [`AliasMap`].
///
/// Takes a slice of [`soll_vitest_config::types::AliasEntry`] values and
/// produces an [`AliasMap`] with the same entries in the same order. The
/// conversion is necessary because the vitest-config crate defines its own
/// `AliasEntry` type (focused on extraction) while the resolver crate defines
/// a separate type (focused on resolution).
fn build_alias_map(entries: &[soll_vitest_config::types::AliasEntry]) -> AliasMap {
    AliasMap {
        entries: entries
            .iter()
            .map(|e| ResolverAliasEntry {
                find: e.find.clone(),
                replacement: e.replacement.clone(),
            })
            .collect(),
    }
}

/// Builds a merged [`AliasMap`] with test aliases first, then resolve aliases.
///
/// `test.alias` entries come first so they take priority over `resolve.alias`
/// entries when both define the same pattern, because [`AliasMap::resolve`]
/// returns the first match. This mirrors Vitest's runtime behaviour where
/// test-specific aliases override general resolve aliases.
fn build_merged_alias_map(
    test_aliases: &[soll_vitest_config::types::AliasEntry],
    resolve_aliases: &[soll_vitest_config::types::AliasEntry],
) -> AliasMap {
    let mut entries = Vec::with_capacity(test_aliases.len() + resolve_aliases.len());
    for e in test_aliases {
        entries.push(ResolverAliasEntry {
            find: e.find.clone(),
            replacement: e.replacement.clone(),
        });
    }
    for e in resolve_aliases {
        entries.push(ResolverAliasEntry {
            find: e.find.clone(),
            replacement: e.replacement.clone(),
        });
    }
    AliasMap { entries }
}

/// Known vitest config file extensions, tried in priority order.
///
/// When a workspace project glob matches a directory, we probe for a vitest
/// config file inside that directory using these extensions. The first match
/// wins, mirroring Vitest's own resolution order.
const VITEST_CONFIG_EXTENSIONS: &[&str] = &["ts", "js", "mjs", "cjs", "mts"];

/// Find a vitest config file in a given directory by probing known extensions.
///
/// Searches the file set for `{dir}/vitest.config.{ext}` where `ext` cycles
/// through [`VITEST_CONFIG_EXTENSIONS`]. Returns the first match, or `None`
/// if no config file exists in the directory.
fn find_config_in_dir(dir: &str, file_set: &FxHashSet<String>) -> Option<String> {
    for ext in VITEST_CONFIG_EXTENSIONS {
        let candidate = if dir.is_empty() {
            format!("vitest.config.{ext}")
        } else {
            format!("{dir}/vitest.config.{ext}")
        };
        if file_set.contains(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn open_dirs(count: usize) -> Vec<String> {
        (0..count).map(|k| format!("packages/p{k}")).collect()
    }

    fn candidates_for(dirs: &[String], files: &[String]) -> Vec<Vec<usize>> {
        let mut open_dir_index: FxHashMap<&str, Vec<usize>> = FxHashMap::default();
        for (index, dir) in dirs.iter().enumerate() {
            open_dir_index.entry(dir.as_str()).or_default().push(index);
        }
        let config_dir_index = FxHashMap::default();
        let package_dir_index = FxHashMap::default();
        let candidates = Candidates {
            single_config: false,
            all_config_indices: &[],
            config_dir_index: &config_dir_index,
            package_dir_index: &package_dir_index,
            open_dir_index: &open_dir_index,
        };
        files.iter().map(|file| candidates.for_file(file)).collect()
    }

    fn files_of(dirs: &[String]) -> Vec<String> {
        dirs.iter()
            .flat_map(|dir| (0..5).map(move |f| format!("{dir}/a{f}.test.mjs")))
            .collect()
    }

    fn best_of_five(dirs: &[String]) -> Duration {
        let files = files_of(dirs);
        (0..5)
            .map(|_| {
                let start = Instant::now();
                let found = candidates_for(dirs, &files);
                let elapsed = start.elapsed();
                assert_eq!(found.len(), files.len());
                elapsed
            })
            .min()
            .expect("five runs")
    }

    #[test]
    fn open_config_lookup_grows_linearly_with_the_config_count() {
        let small = best_of_five(&open_dirs(800));
        let large = best_of_five(&open_dirs(3200));
        let ratio = large.as_secs_f64() / small.as_secs_f64();
        assert!(
            ratio < 8.0,
            "4 times the configs took {ratio:.1} times as long ({small:?} to {large:?})"
        );
    }

    #[test]
    fn open_config_in_a_parent_folder_is_a_candidate() {
        let dirs = vec!["packages".to_owned()];
        let found = candidates_for(&dirs, &["packages/p0/src/a.test.ts".to_owned()]);
        assert_eq!(found, vec![vec![0]]);
    }

    #[test]
    fn open_config_in_the_same_folder_is_a_candidate() {
        let dirs = vec!["packages/p0".to_owned()];
        let found = candidates_for(&dirs, &["packages/p0/a.test.ts".to_owned()]);
        assert_eq!(found, vec![vec![0]]);
    }

    #[test]
    fn open_config_in_a_sibling_folder_is_not_a_candidate() {
        let dirs = vec!["packages/p0".to_owned(), "packages/p01".to_owned()];
        let found = candidates_for(
            &dirs,
            &[
                "packages/p1/a.test.ts".to_owned(),
                "packages/p01/a.test.ts".to_owned(),
            ],
        );
        assert_eq!(found, vec![vec![], vec![1]]);
    }

    #[test]
    fn open_config_of_the_root_folder_is_a_candidate_for_every_file() {
        let dirs = vec![String::new()];
        let found = candidates_for(&dirs, &["a.test.ts".to_owned(), "x/y/b.test.ts".to_owned()]);
        assert_eq!(found, vec![vec![0], vec![0]]);
    }

    #[test]
    fn open_configs_keep_the_order_of_their_index() {
        let dirs = vec![
            "packages/p0".to_owned(),
            String::new(),
            "packages".to_owned(),
        ];
        let found = candidates_for(&dirs, &["packages/p0/a.test.ts".to_owned()]);
        assert_eq!(found, vec![vec![0, 1, 2]]);
    }

    #[test]
    fn equal_pattern_lists_share_one_glob_set() {
        let mut memo = GlobSetMemo::default();
        let patterns = vec!["**/*.test.ts".to_owned()];
        let first = memo.get(&patterns);
        let second = memo.get(&patterns);
        let other = memo.get(&["**/*.spec.ts".to_owned()]);
        assert!(Arc::ptr_eq(&first, &second));
        assert!(!Arc::ptr_eq(&first, &other));
        assert!(first.is_match("a/b.test.ts"));
        assert!(!other.is_match("a/b.test.ts"));
    }
}
