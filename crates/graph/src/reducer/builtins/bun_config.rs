//! GraphReducer that wires Bun test configuration into the import graph.
//!
//! Reads `"bun_config"` annotations from the facts map (placed there by
//! `BunConfigCollector`), resolves preload scripts to file or external edges,
//! creates env file edges, and assigns test files to their closest config via
//! test → config edges based on bun's hardcoded test file patterns.
//!
//! # Pipeline position
//!
//! Registered as an always-on [`GraphReducer`] in [`compose_pipeline`] after
//! [`JestConfigReducer`]. It runs after all specifier reducers have resolved
//! import edges and before enrichment reducers attach metadata.
//!
//! [`compose_pipeline`]: crate::compose::compose_pipeline
//! [`JestConfigReducer`]: super::jest_config::JestConfigReducer

use std::path::PathBuf;

use globset::{Glob, GlobSet, GlobSetBuilder};
use rustc_hash::{FxHashMap, FxHashSet};
use soll_core::FileId;
use soll_facts::custom::bun_config::{BunTestConfig, BUN_CONFIG};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// Bun test file suffixes — the portion between the base name and the extension.
///
/// Bun uses hardcoded patterns rather than configurable `testMatch` globs.
/// A file is a test if its stem ends with one of these suffixes before the
/// file extension.
const TEST_SUFFIXES: &[&str] = &[".test", "_test", ".spec", "_spec"];

/// File extensions that bun recognises for test files.
///
/// Combined with [`TEST_SUFFIXES`] to form the full set of test file patterns.
const TEST_EXTENSIONS: &[&str] = &[".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts"];

/// Env file names that bun loads automatically during test runs.
///
/// These are resolved relative to the config file's directory. Edges are only
/// created when the corresponding file node already exists in the graph.
const ENV_FILES: &[&str] = &[".env", ".env.test", ".env.test.local"];

/// GraphReducer that wires Bun test configuration into the import graph.
///
/// When the facts map contains files with a `"bun_config"` annotation (placed
/// by `BunConfigCollector`), this reducer:
///
/// 1. Adds an external edge from each config file to the `"bun"` package.
/// 2. Resolves preload scripts to graph file edges (relative paths) or
///    external package edges (bare specifiers).
/// 3. Creates edges to env files (`.env`, `.env.test`, `.env.test.local`)
///    when those files exist in the graph.
/// 4. Assigns test files to their closest config via test → config edges,
///    using bun's hardcoded test file patterns filtered by `root` and
///    `pathIgnorePatterns`.
///
/// When no `"bun_config"` annotations exist, the reducer is a no-op.
#[derive(Debug)]
pub struct BunConfigReducer;

impl BunConfigReducer {
    /// Creates a new `BunConfigReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for BunConfigReducer {
    /// Returns a new `BunConfigReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for BunConfigReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "BunConfig"
    }

    /// Apply Bun configuration reduction to the graph.
    ///
    /// Scans for `"bun_config"` annotations, resolves preload scripts and env
    /// files, compiles test matchers, and creates test → config edges.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Find config nodes — collect (file_id, config_path, BunTestConfig).
        let configs: Vec<(FileId, String, BunTestConfig)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let config: BunTestConfig = fact.annotations.get(&BUN_CONFIG)?;
                let path_str = fact.path.as_str().to_owned();
                Some((fact.file_id, path_str, config))
            })
            .collect();

        if configs.is_empty() {
            return;
        }

        // Step 2: Process each config node.
        // Collect all edges and external edges to add, to avoid borrow conflicts.
        let mut edges_to_add: Vec<FileEdge> = Vec::new();
        let mut external_edges: Vec<(FileId, String)> = Vec::new();

        for (config_id, config_path, config) in &configs {
            let config_dir = parent_dir(config_path);

            // 2a: Add bun package edge.
            external_edges.push((*config_id, "bun".to_owned()));

            // 2b: Resolve preload scripts.
            for specifier in &config.preload {
                resolve_preload(
                    *config_id,
                    &config_dir,
                    specifier,
                    ctx,
                    &mut edges_to_add,
                    &mut external_edges,
                );
            }

            // 2c: Resolve env files.
            resolve_env_files(*config_id, &config_dir, ctx, &mut edges_to_add);
        }

        // Apply collected edges.
        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
        for (file_id, pkg_name) in &external_edges {
            ctx.graph.add_file_to_external_edge(*file_id, pkg_name);
        }

        // Step 3: Compile test matchers and assign tests to configs.
        let compiled_configs: Vec<CompiledConfig> = configs
            .iter()
            .filter_map(|(config_id, config_path, config)| {
                let ignore_set = build_ignore_set(&config.path_ignore_patterns)?;
                let config_dir = parent_dir(config_path);
                let root_prefix = compute_root_prefix(&config_dir, config.root.as_deref());
                Some(CompiledConfig {
                    config_id: *config_id,
                    config_dir,
                    root_prefix,
                    ignore_set,
                })
            })
            .collect();

        // Collect all file nodes and their paths (avoid borrowing graph while mutating).
        let all_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes_by_path()
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        // Pre-build directory → config index for O(1) lookups.
        let config_dir_index: FxHashMap<&str, usize> = compiled_configs
            .iter()
            .enumerate()
            .map(|(i, c)| (c.config_dir.as_str(), i))
            .collect();

        // Pre-build config ID set for O(1) skip check.
        let config_ids: FxHashSet<FileId> = compiled_configs.iter().map(|c| c.config_id).collect();

        let single_config = compiled_configs.len() == 1;

        let mut test_edges: Vec<FileEdge> = Vec::new();

        for (file_id, file_path) in &all_nodes {
            // Skip config files themselves.
            if config_ids.contains(file_id) {
                continue;
            }

            // Find the config to test against.
            let config = if single_config {
                Some(&compiled_configs[0])
            } else {
                find_closest_config(file_path, &compiled_configs, &config_dir_index)
            };

            if let Some(cfg) = config {
                if is_bun_test_file(file_path, &cfg.root_prefix, &cfg.ignore_set) {
                    test_edges.push(FileEdge {
                        from: *file_id,
                        to: cfg.config_id,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                        raw_specifier: None,
                    });
                }
            }
        }

        for edge in test_edges {
            ctx.graph.add_edge(edge);
        }
    }
}

/// Compiled config info for test matching.
struct CompiledConfig {
    /// FileId of the bunfig.toml config file.
    config_id: FileId,
    /// Parent directory of the config file (root-relative, no trailing slash).
    config_dir: String,
    /// Root-relative prefix that test files must start with.
    ///
    /// Computed from config_dir + root option. Empty string means no restriction.
    root_prefix: String,
    /// Compiled glob set for pathIgnorePatterns.
    ignore_set: GlobSet,
}

/// Resolve a single preload script specifier from a Bun config.
///
/// Relative specifiers (starting with `./` or `../`) are resolved relative to
/// the config directory and create file edges. Bare specifiers are added as
/// external package edges.
fn resolve_preload(
    config_id: FileId,
    config_dir: &str,
    specifier: &str,
    ctx: &mut ReducerContext<'_>,
    edges: &mut Vec<FileEdge>,
    external_edges: &mut Vec<(FileId, String)>,
) {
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
        // Bare specifier → external edge.
        external_edges.push((config_id, specifier.to_owned()));
    }
}

/// Resolve env files relative to the config directory.
///
/// For each env file name in [`ENV_FILES`], looks up whether a node with the
/// resolved path already exists in the graph. Only creates edges to env files
/// that are present — missing env files are silently skipped.
fn resolve_env_files(
    config_id: FileId,
    config_dir: &str,
    ctx: &mut ReducerContext<'_>,
    edges: &mut Vec<FileEdge>,
) {
    for env_name in ENV_FILES {
        let env_path = if config_dir.is_empty() {
            (*env_name).to_owned()
        } else {
            format!("{config_dir}/{env_name}")
        };

        let env_id = FileId::new(ctx.interner.intern(&env_path));

        // Only create edge if the env file node exists in the graph.
        if ctx.graph.node(env_id).is_some() {
            edges.push(FileEdge {
                from: config_id,
                to: env_id,
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: None,
            });
        }
    }
}

/// Build a [`GlobSet`] from pathIgnorePatterns.
///
/// Returns `Some(GlobSet)` on success (even if empty), or `None` if any
/// pattern fails to compile (in which case the config is skipped).
fn build_ignore_set(patterns: &[String]) -> Option<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        match Glob::new(pattern) {
            Ok(glob) => {
                builder.add(glob);
            }
            Err(_) => return None,
        }
    }
    builder.build().ok()
}

/// Compute the root-relative prefix that test files must start with.
///
/// When `root` is `Some("src")` and config_dir is `"packages/ui"`, returns
/// `"packages/ui/src"`. When `root` is `None`, returns an empty string
/// (no restriction).
fn compute_root_prefix(config_dir: &str, root: Option<&str>) -> String {
    match root {
        Some(root_dir) => {
            if config_dir.is_empty() {
                root_dir.to_owned()
            } else {
                format!("{config_dir}/{root_dir}")
            }
        }
        None => String::new(),
    }
}

/// Check whether a file path matches bun's hardcoded test file patterns.
///
/// A file is a bun test file if:
/// 1. Its name ends with one of the recognised suffix+extension combinations
///    (e.g. `.test.ts`, `_spec.jsx`).
/// 2. It starts with the root prefix (if configured).
/// 3. It is not excluded by any pathIgnorePattern glob.
fn is_bun_test_file(file_path: &str, root_prefix: &str, ignore_set: &GlobSet) -> bool {
    // Check root scoping first.
    if !root_prefix.is_empty() && !file_path.starts_with(root_prefix) {
        return false;
    }

    // Check ignore patterns.
    if ignore_set.is_match(file_path) {
        return false;
    }

    // Check if the filename matches bun's hardcoded test patterns.
    for suffix in TEST_SUFFIXES {
        for ext in TEST_EXTENSIONS {
            let pattern = format!("{suffix}{ext}");
            if file_path.ends_with(&pattern) {
                return true;
            }
        }
    }

    false
}

/// Returns the parent directory of a root-relative path.
///
/// For `"packages/ui/bunfig.toml"` returns `"packages/ui"`.
/// For `"bunfig.toml"` returns `""` (empty = root).
fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(pos) => path[..pos].to_owned(),
        None => String::new(),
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
    // Use std::path to normalize.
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

/// Find the closest config to a file by walking up directory segments.
///
/// Uses a pre-built `config_dir_index` for O(1) directory lookups instead
/// of scanning all configs per directory level.
fn find_closest_config<'a>(
    file_path: &str,
    configs: &'a [CompiledConfig],
    config_dir_index: &FxHashMap<&str, usize>,
) -> Option<&'a CompiledConfig> {
    let mut end = file_path.rfind('/').unwrap_or(0);
    loop {
        let dir = if end == 0 { "" } else { &file_path[..end] };
        if let Some(&idx) = config_dir_index.get(dir) {
            return Some(&configs[idx]);
        }
        if dir.is_empty() {
            return None;
        }
        end = dir.rfind('/').unwrap_or(0);
    }
}
