//! GraphReducer that wires Playwright config and setup files into browser-test nodes.
//!
//! After [`BrowserTestReducer`] runs and materializes test→chunk edges, this
//! reducer scans the graph for:
//!
//! - **Browser-test nodes**: any node that has at least one outgoing edge
//!   pointing to a chunk node (a node annotated with
//!   `CHUNK_KIND_KEY == "chunk"`). These are the test files that Playwright
//!   exercises.
//! - **Playwright config nodes**: any [`FileNode`] annotated with
//!   `PLAYWRIGHT_CONFIG_KEY == "playwright_config"`.
//! - **Playwright setup nodes**: any [`FileNode`] annotated with
//!   `PLAYWRIGHT_SETUP_KEY == "playwright_setup"`.
//!
//! For every (test, config) pair it adds a `FileEdge`:
//!
//! ```text
//! test ──Resolved──► playwright.config.*
//! ```
//!
//! For every (test, setup) pair it adds a `FileEdge`:
//!
//! ```text
//! test ──Resolved──► global-setup.*
//! ```
//!
//! The forward edge encodes "the test depends on the config/setup file". The
//! reverse graph therefore reaches every test from `playwright.config.*` and
//! `global-setup.*`, so the affected-set BFS correctly marks all browser tests
//! as affected when the config or setup file changes.
//!
//! # Pipeline position
//!
//! Registered immediately after [`BrowserTestReducer`] in [`compose_pipeline`],
//! gated by `config.analysis.browser_test`. It must run after
//! `BrowserTestReducer` so that test→chunk edges already exist in the graph
//! when this reducer identifies browser-test nodes.
//!
//! # No-op conditions
//!
//! - When the graph contains no browser-test nodes (nodes with test→chunk edges).
//! - When the graph contains neither playwright config nor setup nodes.
//!
//! Either empty set on either side causes the reducer to return immediately
//! without touching the graph.
//!
//! [`BrowserTestReducer`]: crate::reducer::builtins::browser_test::BrowserTestReducer
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use soll_core::FileId;
use soll_facts::custom::playwright_config::{
    PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE, PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
};

use crate::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// GraphReducer that adds `test → playwright.config` and `test → global-setup`
/// edges to the import graph.
///
/// Identifies browser-test nodes by inspecting their outgoing edges: a node is
/// a "browser test" if at least one of its outgoing edges targets a chunk node
/// (a node annotated with `CHUNK_KIND_KEY == "chunk"`). This relies on
/// [`BrowserTestReducer`] having already run to create those test→chunk edges.
///
/// Once the test nodes are identified, the reducer pairs each one with every
/// Playwright config node (annotated with [`PLAYWRIGHT_CONFIG_KEY`]) and every
/// Playwright setup node (annotated with [`PLAYWRIGHT_SETUP_KEY`]), creating
/// a [`FileEdge`] for each pair.
///
/// This is a pure graph-inspection reducer: it does not read any files from
/// disk or the plugin store. All information it needs is already present in
/// the graph by the time it runs.
///
/// [`BrowserTestReducer`]: crate::reducer::builtins::browser_test::BrowserTestReducer
/// [`PlaywrightConfigCollector`]: soll_facts::custom::playwright_config::PlaywrightConfigCollector
#[derive(Debug)]
pub struct PlaywrightConfigReducer;

impl PlaywrightConfigReducer {
    /// Creates a new `PlaywrightConfigReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PlaywrightConfigReducer {
    /// Returns a new `PlaywrightConfigReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for PlaywrightConfigReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "PlaywrightConfig"
    }

    /// Scan the graph for browser-test nodes, playwright config nodes, and
    /// playwright setup nodes, then wire edges between them.
    ///
    /// Steps:
    /// 1. Collect all node IDs with `PLAYWRIGHT_CONFIG_KEY == "playwright_config"`.
    /// 2. Collect all node IDs with `PLAYWRIGHT_SETUP_KEY == "playwright_setup"`.
    /// 3. Return immediately (no-op) when both config and setup lists are empty.
    /// 4. Identify browser-test nodes: nodes that have at least one outgoing
    ///    edge targeting a chunk node (`CHUNK_KIND_KEY == "chunk"`).
    /// 5. Return immediately (no-op) when no browser-test nodes are found.
    /// 6. For each (test, config) pair: add a `FileEdge` with
    ///    `kind: Resolved`, `is_type_only: false`, `symbol_flow: None`.
    /// 7. For each (test, setup) pair: add a `FileEdge` with the same properties.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Collect playwright config node IDs.
        let config_ids: Vec<FileId> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| {
                n.annotations.get(&PLAYWRIGHT_CONFIG_KEY).as_deref()
                    == Some(PLAYWRIGHT_CONFIG_VALUE)
            })
            .map(|n| n.file_id)
            .collect();

        // Step 2: Collect playwright setup node IDs.
        let setup_ids: Vec<FileId> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| {
                n.annotations.get(&PLAYWRIGHT_SETUP_KEY).as_deref() == Some(PLAYWRIGHT_SETUP_VALUE)
            })
            .map(|n| n.file_id)
            .collect();

        // Step 3: No-op when neither config nor setup nodes exist — nothing to wire.
        if config_ids.is_empty() && setup_ids.is_empty() {
            return;
        }

        // Step 4: Identify browser-test nodes by finding nodes with at least one
        // outgoing edge that targets a chunk node. Collect all node IDs first to
        // avoid borrowing the graph while iterating edges.
        let all_node_ids: Vec<FileId> = ctx.graph.nodes_by_path().map(|n| n.file_id).collect();

        let test_ids: Vec<FileId> = all_node_ids
            .into_iter()
            .filter(|&node_id| {
                ctx.graph.imports(node_id).any(|edge| {
                    ctx.graph
                        .node(edge.to)
                        .map(|target| {
                            target.annotations.get(&CHUNK_KIND_KEY).as_deref()
                                == Some(CHUNK_KIND_VALUE)
                        })
                        .unwrap_or(false)
                })
            })
            .collect();

        let mut edges_to_add: Vec<FileEdge> = spec_edges(ctx, &config_ids, &setup_ids);

        // Step 5: No-op when no browser-test nodes exist.
        if test_ids.is_empty() {
            for edge in edges_to_add {
                ctx.graph.add_edge(edge);
            }
            return;
        }

        // Steps 6 & 7: Add test→config and test→setup edges for every pair.

        for &test in &test_ids {
            for &config in &config_ids {
                edges_to_add.push(FileEdge {
                    from: test,
                    to: config,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
            for &setup in &setup_ids {
                edges_to_add.push(FileEdge {
                    from: test,
                    to: setup,
                    kind: EdgeKind::Resolved,
                    is_type_only: false,
                    symbol_flow: None,
                    raw_specifier: None,
                });
            }
        }

        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
    }
}

const PLAYWRIGHT_TEST_PACKAGE: &str = "@playwright/test";

struct ConfigEntry {
    id: FileId,
    dir: String,
    test_dir: Option<String>,
    test_match: Option<Vec<String>>,
}

impl ConfigEntry {
    fn can_match(&self, spec_path: &str) -> bool {
        self.test_match.as_ref().is_none_or(|patterns| {
            patterns
                .iter()
                .any(|pattern| pattern_may_match(pattern, spec_path))
        })
    }

    fn names_test_dir_of(&self, spec_path: &str) -> bool {
        self.test_dir
            .as_ref()
            .is_some_and(|test_dir| is_under(spec_path, test_dir))
    }
}

fn spec_edges(
    ctx: &ReducerContext<'_>,
    config_ids: &[FileId],
    setup_ids: &[FileId],
) -> Vec<FileEdge> {
    let path_of = |id: FileId| ctx.graph.node(id).map(|n| n.path.as_str().to_owned());
    let configs: Vec<ConfigEntry> = config_ids
        .iter()
        .filter_map(|&id| {
            let path = path_of(id)?;
            let dir = directory_of(&path);
            let text = ctx.vfs.read_to_string(&ctx.root.join(&path)).ok();
            let test_dir = text
                .as_deref()
                .and_then(|text| literal_option(text, "testDir"))
                .and_then(|values| match values.as_slice() {
                    [value] => resolve_dir(&dir, value),
                    _ => None,
                });
            let test_match = text
                .as_deref()
                .and_then(|text| literal_option(text, "testMatch"));
            Some(ConfigEntry {
                id,
                dir,
                test_dir,
                test_match,
            })
        })
        .collect();
    let setups: Vec<(FileId, String)> = setup_ids
        .iter()
        .filter_map(|&id| path_of(id).map(|p| (id, p)))
        .collect();
    let specs: Vec<FileId> = ctx
        .graph
        .files_importing_external(PLAYWRIGHT_TEST_PACKAGE)
        .iter()
        .copied()
        .filter(|id| !config_ids.contains(id) && !setup_ids.contains(id))
        .collect();
    let spec_paths: Vec<String> = specs.iter().filter_map(|&id| path_of(id)).collect();
    let mut edges = Vec::new();
    for spec in specs {
        let Some(spec_path) = path_of(spec) else {
            continue;
        };
        let candidates: Vec<&ConfigEntry> = configs
            .iter()
            .filter(|config| config.can_match(&spec_path))
            .collect();
        let mut owners: Vec<&ConfigEntry> = candidates
            .iter()
            .copied()
            .filter(|config| is_under(&spec_path, &config.dir))
            .max_by_key(|config| config.dir.len())
            .or_else(|| {
                candidates
                    .iter()
                    .copied()
                    .filter(|config| {
                        !config.dir.is_empty()
                            && is_under(&spec_path, &directory_of(&config.dir))
                            && !has_spec_below(&spec_paths, &config.dir)
                    })
                    .max_by_key(|config| config.dir.len())
            })
            .into_iter()
            .collect();
        for config in &candidates {
            if config.names_test_dir_of(&spec_path)
                && !owners.iter().any(|owner| owner.id == config.id)
            {
                owners.push(config);
            }
        }
        for owner in owners {
            edges.push(spec_edge(spec, owner.id));
            for (setup, setup_path) in &setups {
                if is_under(setup_path, &owner.dir) {
                    edges.push(spec_edge(spec, *setup));
                }
            }
        }
    }
    edges
}

fn literal_option(text: &str, key: &str) -> Option<Vec<String>> {
    if text.contains("projects") {
        return None;
    }
    let mut found = text.match_indices(key).filter(|(at, _)| {
        let before = text[..*at].chars().next_back();
        let after = text[at + key.len()..].trim_start();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
            && after.starts_with(':')
    });
    let (at, _) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let rest = text[at + key.len()..].trim_start()[1..].trim_start();
    if let Some(list) = rest.strip_prefix('[') {
        let (body, _) = list.split_once(']')?;
        let mut values = Vec::new();
        for element in body.split(',') {
            let element = element.trim();
            if element.is_empty() {
                continue;
            }
            values.push(string_literal(element)?);
        }
        return Some(values);
    }
    let end = rest.find([',', '}', '\n']).unwrap_or(rest.len());
    string_literal(rest[..end].trim()).map(|value| vec![value])
}

fn string_literal(text: &str) -> Option<String> {
    let quote = text
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let inner = text.strip_prefix(quote)?.strip_suffix(quote)?;
    (!inner.contains(quote) && !inner.contains('\\') && !inner.contains("${"))
        .then(|| inner.to_owned())
}

fn resolve_dir(base: &str, relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = base.split('/').filter(|part| !part.is_empty()).collect();
    for part in relative.split('/') {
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

fn pattern_may_match(pattern: &str, spec_path: &str) -> bool {
    let Some(name_glob) = pattern.strip_prefix("**/") else {
        return true;
    };
    if name_glob.contains(['/', '{', '}', '[', ']', '(', ')', '!', '+', '@']) {
        return true;
    }
    let name = spec_path.rsplit('/').next().unwrap_or(spec_path);
    globset::GlobBuilder::new(name_glob)
        .case_insensitive(true)
        .build()
        .map_or(true, |glob| glob.compile_matcher().is_match(name))
}

fn has_spec_below(spec_paths: &[String], dir: &str) -> bool {
    spec_paths
        .iter()
        .any(|path| is_spec_file_name(path) && is_under(path, dir))
}

fn is_spec_file_name(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.contains(".spec.") || name.contains(".test.")
}

fn directory_of(path: &str) -> String {
    path.rfind('/')
        .map(|i| path[..i].to_owned())
        .unwrap_or_default()
}

fn is_under(path: &str, dir: &str) -> bool {
    dir.is_empty()
        || path
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/'))
}

fn spec_edge(from: FileId, to: FileId) -> FileEdge {
    FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    }
}
