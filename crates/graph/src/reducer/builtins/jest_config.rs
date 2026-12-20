//! GraphReducer that wires Jest configuration files into the import graph.
//!
//! Reads `"jest_config"` annotations from the facts map (placed there by
//! `JestConfigCollector`), resolves file references (presets, setup files,
//! transforms, etc.), creates test → config edges so that a config change
//! invalidates all associated tests, and adds external package edges for
//! bare-specifier dependencies (e.g. `@swc/jest`, `ts-jest`).
//!
//! # Pipeline position
//!
//! Registered as an always-on [`GraphReducer`] in [`compose_pipeline`] between
//! specifier resolution and enrichment. It runs after all specifier reducers
//! have resolved import edges and before enrichment reducers attach metadata.
//!
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use std::path::PathBuf;

use globset::{Glob, GlobSet, GlobSetBuilder};
use soll_core::FileId;
use soll_facts::custom::jest_config::JEST_CONFIG;
use soll_jest_config::types::{ConfigFileRef, ConfigOption, JestConfig};

use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// GraphReducer that wires Jest configuration into the import graph.
///
/// When the facts map contains files with a `"jest_config"` annotation (placed
/// by `JestConfigCollector`), this reducer:
///
/// 1. Adds an external edge from each config file to the `"jest"` package.
/// 2. Resolves file refs (globalSetup, transforms, presets, etc.) to graph
///    edges or external package edges.
/// 3. Compiles `testMatch` / `testPathIgnorePatterns` and assigns test files
///    to their closest config via test → config edges.
///
/// When no `"jest_config"` annotations exist, the reducer is a no-op.
#[derive(Debug)]
pub struct JestConfigReducer;

impl JestConfigReducer {
    /// Creates a new `JestConfigReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for JestConfigReducer {
    /// Returns a new `JestConfigReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for JestConfigReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "JestConfig"
    }

    /// Apply Jest configuration reduction to the graph.
    ///
    /// Scans for `"jest_config"` annotations, resolves file refs, compiles
    /// test matchers, and creates test → config edges.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Find config nodes — collect (file_id, config_dir, JestConfig).
        let configs: Vec<(FileId, String, JestConfig)> = ctx
            .facts
            .iter()
            .filter_map(|(_fid, fact)| {
                let config: JestConfig = fact.annotations.get(&JEST_CONFIG)?;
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

            // 2a: Add jest package edge.
            external_edges.push((*config_id, "jest".to_owned()));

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
        }

        // Apply collected edges.
        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
        for (file_id, pkg_name) in &external_edges {
            ctx.graph.add_file_to_external_edge(*file_id, pkg_name);
        }

        // Step 3: Compile test matchers and assign tests to configs.
        // Deduplicate GlobSets — most configs share the same testMatch patterns.
        let mut glob_cache: rustc_hash::FxHashMap<Vec<String>, GlobSet> =
            rustc_hash::FxHashMap::default();

        let compiled_configs: Vec<CompiledConfig> = configs
            .iter()
            .map(|(config_id, config_path, config)| {
                let test_match = glob_cache
                    .entry(config.test_match.clone())
                    .or_insert_with(|| build_glob_set(&config.test_match))
                    .clone();
                CompiledConfig {
                    config_id: *config_id,
                    config_dir: parent_dir(config_path),
                    test_match,
                    test_path_ignore_patterns: config.test_path_ignore_patterns.clone(),
                }
            })
            .collect();

        // Pre-build directory → config index for O(1) lookups.
        let config_dir_index: rustc_hash::FxHashMap<&str, usize> = compiled_configs
            .iter()
            .enumerate()
            .map(|(i, c)| (c.config_dir.as_str(), i))
            .collect();

        // Pre-build config ID set for O(1) skip check.
        let config_ids: rustc_hash::FxHashSet<soll_core::FileId> =
            compiled_configs.iter().map(|c| c.config_id).collect();

        // Collect all file nodes and their paths (avoid borrowing graph while mutating).
        let all_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes_by_path()
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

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
                if matches_test_patterns(file_path, &cfg.test_match, &cfg.test_path_ignore_patterns)
                {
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
///
/// Holds a pre-built `GlobSet` for `testMatch` patterns so that glob compilation
/// happens once per config rather than once per file.
struct CompiledConfig {
    /// FileId of the jest config file.
    config_id: FileId,
    /// Parent directory of the config file (root-relative, no trailing slash).
    config_dir: String,
    /// Pre-compiled glob set built from `testMatch` patterns.
    test_match: GlobSet,
    /// Patterns to exclude from test matching (substring match).
    test_path_ignore_patterns: Vec<String>,
}

/// Resolve a single file reference from a Jest config.
///
/// Relative specifiers (starting with `./` or `../`) are resolved relative to
/// the config directory. Bare specifiers are added as external package edges.
fn resolve_file_ref(
    config_id: FileId,
    config_dir: &str,
    file_ref: &ConfigFileRef,
    ctx: &mut ReducerContext<'_>,
    edges: &mut Vec<FileEdge>,
    external_edges: &mut Vec<(FileId, String)>,
) {
    let specifier = &file_ref.specifier;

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
    } else if file_ref.option == ConfigOption::Preset {
        // Bare specifier preset: check workspace topology, fallback to external.
        if let Some(pkg) = ctx.topology.find_by_name(specifier) {
            // Resolve to entry point.
            let entry = pkg
                .source_entry
                .as_deref()
                .or(pkg.main_entry.as_deref())
                .unwrap_or("index.js");
            let entry_path = format!(
                "{}/{}",
                pkg.path.to_string_lossy().trim_start_matches('/'),
                entry
            );
            let entry_id = FileId::new(ctx.interner.intern(&entry_path));
            edges.push(FileEdge {
                from: config_id,
                to: entry_id,
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: None,
            });
        } else {
            external_edges.push((config_id, specifier.to_owned()));
        }
    } else {
        // Bare specifier non-preset → external edge.
        external_edges.push((config_id, specifier.to_owned()));
    }
}

/// Returns the parent directory of a root-relative path.
///
/// For `"packages/ui/jest.config.js"` returns `"packages/ui"`.
/// For `"jest.config.js"` returns `""` (empty = root).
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
/// For config dir `"packages/ui"` and specifier `"./setup.js"`, returns
/// `"packages/ui/setup.js"`. Handles `../` by walking up path segments.
fn resolve_relative_path(config_dir: &str, specifier: &str) -> String {
    // Use std::path to normalize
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
    config_dir_index: &rustc_hash::FxHashMap<&str, usize>,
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

/// Build a `GlobSet` from a slice of glob pattern strings.
///
/// Compiles each pattern into a `globset::Glob` and combines them into a
/// single `GlobSet` for efficient multi-pattern matching. Patterns that fail
/// to compile are silently skipped (invalid patterns should not crash the
/// reducer — they simply never match).
fn build_glob_set(patterns: &[String]) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        if let Ok(glob) = Glob::new(pattern) {
            builder.add(glob);
        }
    }
    // build() only fails if no patterns were added — return an empty set.
    builder.build().unwrap_or_else(|_| {
        GlobSetBuilder::new()
            .build()
            .expect("empty GlobSet should always build")
    })
}

/// Common test file suffixes used by Jest's default `testMatch` patterns.
///
/// Used as a cheap pre-filter before expensive glob matching. If a file
/// doesn't contain any of these substrings, it cannot match the standard
/// Jest test patterns and the glob can be skipped entirely. This eliminates
/// ~90% of files from glob matching at scale.
const TEST_SUFFIXES: &[&str] = &[
    ".test.",
    ".spec.",
    "_test.",
    "_spec.",
    ".test_",
    ".spec_",
    "__tests__",
];

/// Returns `true` if the file path might be a test file based on common suffixes.
///
/// This is a cheap O(1) check that returns `true` for any file containing
/// a test-related substring. False positives are OK (the glob check refines);
/// false negatives would miss test files, so the list covers all standard Jest patterns.
pub fn might_be_test_file(file_path: &str) -> bool {
    TEST_SUFFIXES.iter().any(|s| file_path.contains(s))
}

/// Check whether a file path matches a pre-compiled `GlobSet` and is not excluded.
///
/// A file matches if:
/// 1. The file path contains a test-related suffix (cheap pre-filter).
/// 2. No `test_path_ignore_patterns` substring is found in the file path.
/// 3. The `test_match` `GlobSet` matches the file path.
///
/// The pre-filter eliminates ~90% of files before the expensive glob match.
/// Jest's `testPathIgnorePatterns` uses regex, but for MVP we use substring
/// matching which covers the common `"node_modules"` pattern.
fn matches_test_patterns(
    file_path: &str,
    test_match: &GlobSet,
    test_path_ignore_patterns: &[String],
) -> bool {
    // Pre-filter: skip files that can't possibly be tests.
    if !might_be_test_file(file_path) {
        return false;
    }

    // Check ignore patterns (substring match).
    for pattern in test_path_ignore_patterns {
        if file_path.contains(pattern.as_str()) {
            return false;
        }
    }

    // Check testMatch via pre-compiled GlobSet.
    test_match.is_match(file_path)
}
