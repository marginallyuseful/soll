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

use soll_core::FileId;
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
                let config: JestConfig = fact.annotations.get("jest_config")?;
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
        // Build compiled config info: (config_id, config_dir, test_match_patterns, ignore_patterns).
        let compiled_configs: Vec<CompiledConfig> = configs
            .iter()
            .map(|(config_id, config_path, config)| CompiledConfig {
                config_id: *config_id,
                config_dir: parent_dir(config_path),
                test_match: config.test_match.clone(),
                test_path_ignore_patterns: config.test_path_ignore_patterns.clone(),
            })
            .collect();

        // Collect all file nodes and their paths (avoid borrowing graph while mutating).
        let all_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes()
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        let single_config = compiled_configs.len() == 1;

        let mut test_edges: Vec<FileEdge> = Vec::new();

        for (file_id, file_path) in &all_nodes {
            // Skip config files themselves.
            if compiled_configs.iter().any(|c| c.config_id == *file_id) {
                continue;
            }

            // Find the config to test against.
            let config = if single_config {
                Some(&compiled_configs[0])
            } else {
                find_closest_config(file_path, &compiled_configs)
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
    /// FileId of the jest config file.
    config_id: FileId,
    /// Parent directory of the config file (root-relative, no trailing slash).
    config_dir: String,
    /// Glob patterns that identify test files.
    test_match: Vec<String>,
    /// Patterns to exclude from test matching.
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
/// For a file at `"packages/ui/src/Button.test.ts"`, checks:
/// 1. `"packages/ui/src"` → any config with that dir?
/// 2. `"packages/ui"` → any config?
/// 3. `"packages"` → any config?
/// 4. `""` (root) → any config?
fn find_closest_config<'a>(
    file_path: &str,
    configs: &'a [CompiledConfig],
) -> Option<&'a CompiledConfig> {
    let mut dir = parent_dir(file_path);
    loop {
        if let Some(cfg) = configs.iter().find(|c| c.config_dir == dir) {
            return Some(cfg);
        }
        match dir.rfind('/') {
            Some(pos) => dir = dir[..pos].to_owned(),
            None => {
                if dir.is_empty() {
                    return None;
                }
                dir = String::new();
            }
        }
    }
}

/// Check whether a file path matches the testMatch patterns and is not excluded.
///
/// A file matches if:
/// 1. Any `testMatch` glob pattern matches the file path.
/// 2. No `testPathIgnorePatterns` substring is found in the file path.
///
/// Jest's `testPathIgnorePatterns` uses regex, but for MVP we use substring
/// matching which covers the common `"node_modules"` pattern.
fn matches_test_patterns(
    file_path: &str,
    test_match: &[String],
    test_path_ignore_patterns: &[String],
) -> bool {
    // Check ignore patterns first (substring match for MVP).
    for pattern in test_path_ignore_patterns {
        if file_path.contains(pattern.as_str()) {
            return false;
        }
    }

    // Check testMatch globs.
    test_match.iter().any(|pat| glob_match(pat, file_path))
}

/// Matches `path` against a glob `pattern` using `*`, `**`, and `?` semantics.
///
/// Lightweight recursive matcher for root-relative paths (forward-slash
/// separated). Supports the three standard glob meta-characters needed for
/// Jest's `testMatch` patterns.
fn glob_match(pattern: &str, path: &str) -> bool {
    glob_match_bytes(pattern.as_bytes(), path.as_bytes())
}

/// Recursive byte-level glob matcher.
///
/// Operates on byte slices to avoid UTF-8 indexing overhead. All
/// meta-characters (`*`, `**`, `?`, `/`) are ASCII so splitting on them
/// is safe even in UTF-8 strings.
fn glob_match_bytes(pat: &[u8], path: &[u8]) -> bool {
    // Handle `**` — the recursive wildcard.
    if pat.starts_with(b"**") {
        let rest_pat = if pat.get(2) == Some(&b'/') {
            &pat[3..]
        } else {
            &pat[2..]
        };
        let mut remaining = path;
        loop {
            if glob_match_bytes(rest_pat, remaining) {
                return true;
            }
            match remaining.iter().position(|&b| b == b'/') {
                Some(pos) => remaining = &remaining[pos + 1..],
                None => return false,
            }
        }
    }

    match (pat.first(), path.first()) {
        (None, None) => true,
        (None, _) => false,
        (Some(_), None) => false,
        (Some(b'*'), _) => {
            let rest_pat = &pat[1..];
            let mut remaining = path;
            loop {
                if glob_match_bytes(rest_pat, remaining) {
                    return true;
                }
                match remaining.first() {
                    Some(&b'/') | None => return false,
                    _ => remaining = &remaining[1..],
                }
            }
        }
        (Some(b'?'), Some(c)) if *c != b'/' => glob_match_bytes(&pat[1..], &path[1..]),
        (Some(b'?'), _) => false,
        (Some(p), Some(c)) if p == c => glob_match_bytes(&pat[1..], &path[1..]),
        _ => false,
    }
}
