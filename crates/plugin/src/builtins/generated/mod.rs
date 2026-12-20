//! Generated-file freshness plugin and sub-modules.
//!
//! This module groups components that implement detection and maintenance of
//! `@soll-generated` headers in dist files. The sub-modules provide the
//! fact collector (header extraction), edge reducer (dist-to-entrypoint edges),
//! and enrichment reducer (staleness computation); this module exposes the
//! top-level [`GeneratedPlugin`] struct that registers them with the pipeline
//! and provides CLI projections.

pub mod collector;
pub mod comment_syntax;
pub mod config;
pub mod header;
pub mod input_hash;
pub mod reducer;
pub mod suggest;

use std::collections::HashSet;

use serde::Serialize;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ProjectionContext, ReducerPhase};

use self::collector::{GeneratedEdgeReducer, GeneratedFileCollector};
use self::config::GeneratedConfig;
use self::reducer::{GeneratedAnnotation, GeneratedFileReducer, GENERATED};

/// One entry in the stale list: the dist file's hash does not match the
/// computed input hash, meaning the generated file is out of date.
#[derive(Debug, Serialize)]
struct StaleEntry {
    /// Root-relative path of the dist file.
    dist: String,
    /// The hash computed from the current transitive import graph.
    expected_hash: String,
    /// The hash embedded in the dist file's `@soll-generated` header.
    actual_hash: String,
    /// The shell command from the `@soll-command` header line, or `None`
    /// when no command was recorded.  Tells the user how to fix staleness.
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

/// One entry in the fresh list: the dist file's hash matches the computed
/// input hash, meaning the generated file is up to date.
#[derive(Debug, Serialize)]
struct FreshEntry {
    /// Root-relative path of the dist file.
    dist: String,
    /// The matching hash (both embedded and computed).
    hash: String,
}

/// One entry in the unstamped list: the dist file has a `@soll-generated`
/// header but no embedded hash, so freshness cannot be determined.
#[derive(Debug, Serialize)]
struct UnstampedEntry {
    /// Root-relative path of the dist file.
    dist: String,
    /// The shell command from the `@soll-command` header line, or `None`
    /// when no command was recorded.  Tells the user how to fix the
    /// unstamped state.
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
}

/// Output of `soll affected generated` and `soll inspect generated`.
///
/// Classifies all generated dist files in the projection scope into three
/// mutually-exclusive categories.
#[derive(Debug, Serialize)]
struct GeneratedProjectionData {
    /// Files whose embedded hash does not match the computed input hash.
    stale: Vec<StaleEntry>,
    /// Files whose embedded hash matches the computed input hash.
    fresh: Vec<FreshEntry>,
    /// Files that carry a `@soll-generated` header but no embedded hash.
    unstamped: Vec<UnstampedEntry>,
}

/// Built-in plugin for generated-file freshness checking.
///
/// Registers the graph reducer and enrichment reducer that detect
/// `@soll-generated` headers and determine whether each dist file is stale.
///
/// The collector and reducer require a [`GeneratedConfig`] to know which files
/// are generated. Source entrypoints are read from `@soll-source` lines in the
/// file headers, not from the config. When `config` is `None` (the default for
/// [`default_plugins`]), the plugin acts as a no-op shell that only provides
/// projection logic. Call [`with_config`](Self::with_config) to populate the
/// config, which is typically loaded from `[plugins.generated]` in soll.toml
/// by the CLI.
///
/// Provides two projections:
/// - `soll affected generated` — classification of generated files in the
///   affected set.
/// - `soll inspect generated` — classification of all generated files in the
///   graph.
#[derive(Debug)]
pub struct GeneratedPlugin {
    /// Runtime configuration loaded from soll.toml.
    ///
    /// When `None`, the plugin contributes no collectors or reducers and the
    /// projections will always return empty classification lists.
    config: Option<GeneratedConfig>,
}

impl Default for GeneratedPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratedPlugin {
    /// Creates a plugin with no config (no-op collector and reducer).
    ///
    /// Use [`with_config`](Self::with_config) to populate the config after
    /// construction.
    pub fn new() -> Self {
        Self { config: None }
    }

    /// Attaches a [`GeneratedConfig`] to the plugin, enabling the collector
    /// and reducer.
    ///
    /// Returns `self` for builder-style chaining.
    pub fn with_config(mut self, config: GeneratedConfig) -> Self {
        self.config = Some(config);
        self
    }
}

impl Plugin for GeneratedPlugin {
    /// Returns the plugin identifier used in config and CLI commands.
    fn name(&self) -> &str {
        "generated"
    }

    /// Returns the generated-file fact collector when config is present.
    ///
    /// The collector extracts `@soll-generated` headers from configured dist
    /// files and writes annotations. It opts into oversized file processing
    /// so that large bundled dist files are still scanned for headers.
    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        match &self.config {
            Some(config) => vec![Box::new(GeneratedFileCollector::new(config.clone()))],
            None => vec![],
        }
    }

    /// Returns no specifier reducers — this plugin has no import resolution logic.
    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    /// Returns the generated-file edge reducer when config is present.
    ///
    /// The edge reducer adds import edges from configured dist files to their
    /// entrypoints, allowing the affected-set BFS to propagate source changes
    /// to dist files automatically. Without config the plugin contributes no
    /// graph reducers (no-op).
    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        match &self.config {
            Some(config) => vec![Box::new(GeneratedEdgeReducer::new(config.clone()))],
            None => vec![],
        }
    }

    /// Returns the generated-file enrichment reducer when config is present.
    ///
    /// The reducer computes input hashes for each configured dist file and
    /// annotates the graph node with staleness information.  Without config the
    /// plugin contributes no reducers (no-op).
    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        match &self.config {
            Some(config) => vec![Box::new(GeneratedFileReducer::new(config.clone()))],
            None => vec![],
        }
    }

    /// Returns `true` when a config is present, because the reducers then
    /// read the headers and the inputs of the generated files.
    fn reads_other_files(&self) -> bool {
        self.config.is_some()
    }

    /// Returns a classification of generated files in the affected set.
    ///
    /// Iterates all files in `ctx.affected`, finds those carrying a
    /// [`GeneratedAnnotation`], and sorts them into stale, fresh, and unstamped
    /// lists. Returns `None` when there is no affected set (e.g. for
    /// `soll inspect` without a specific file).
    fn affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        let Some(affected) = ctx.affected else {
            return Ok(None);
        };
        let data = classify_nodes(
            affected
                .all_files()
                .iter()
                .filter_map(|&file_id| ctx.graph.node(file_id)),
        );
        Ok(Some(Box::new(data)))
    }

    /// Returns a classification of all generated files in the graph.
    ///
    /// Iterates every node in the import graph, finds those carrying a
    /// [`GeneratedAnnotation`], and sorts them into stale, fresh, and unstamped
    /// lists. Returns `None` only when the graph has no generated nodes at all.
    fn inspect_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        #[allow(clippy::disallowed_methods)]
        let data = classify_nodes(ctx.graph.nodes());
        // Return None only when the graph is entirely free of generated nodes.
        if data.stale.is_empty() && data.fresh.is_empty() && data.unstamped.is_empty() {
            return None;
        }
        Some(Box::new(data))
    }
}

/// Classifies an iterator of graph nodes into stale, fresh, and unstamped
/// generated-file entries.
///
/// Only nodes that carry a [`GeneratedAnnotation`] under [`GENERATED`] are
/// included. All three output lists are sorted by dist path for deterministic
/// output.
fn classify_nodes<'a>(
    nodes: impl Iterator<Item = &'a soll_graph::types::FileNode>,
) -> GeneratedProjectionData {
    let mut stale: Vec<StaleEntry> = Vec::new();
    let mut fresh: Vec<FreshEntry> = Vec::new();
    let mut unstamped: Vec<UnstampedEntry> = Vec::new();

    for node in nodes {
        let annotation: Option<GeneratedAnnotation> = node.annotations.get(&GENERATED);
        let Some(ann) = annotation else {
            continue;
        };

        let dist = node.path.as_str().to_owned();

        match (ann.stale, ann.actual_hash) {
            (false, Some(hash)) => {
                fresh.push(FreshEntry { dist, hash });
            }
            (true, Some(actual_hash)) => {
                stale.push(StaleEntry {
                    dist,
                    expected_hash: ann.expected_hash,
                    actual_hash,
                    command: ann.command,
                });
            }
            _ => {
                // stale=true, actual_hash=None → unstamped
                unstamped.push(UnstampedEntry {
                    dist,
                    command: ann.command,
                });
            }
        }
    }

    stale.sort_by(|a, b| a.dist.cmp(&b.dist));
    fresh.sort_by(|a, b| a.dist.cmp(&b.dist));
    unstamped.sort_by(|a, b| a.dist.cmp(&b.dist));

    GeneratedProjectionData {
        stale,
        fresh,
        unstamped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::path::Path;

    use soll_core::{Annotations, FileId, Interner, RootRelativePath};
    use soll_facts::types::FactsMap;
    use soll_graph::affected::AffectedSet;
    use soll_graph::types::{FileNode, ImportGraph};
    use soll_graph::SelectionTask;

    use crate::traits::{Plugin, ProjectionContext};

    #[test]
    fn generated_plugin_name() {
        let plugin = GeneratedPlugin::new();
        assert_eq!(plugin.name(), "generated");
    }

    #[test]
    fn generated_plugin_component_counts() {
        let plugin = GeneratedPlugin::new();
        let enabled = HashSet::new();
        assert_eq!(plugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(plugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn generated_plugin_affected_projection_with_stale() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();

        let id = FileId::new(interner.intern("dist/index.js"));
        let mut annotations = Annotations::new();
        annotations.set(
            &GENERATED,
            &GeneratedAnnotation {
                stale: true,
                expected_hash: "aaaaaaaaaaaaaaaa".to_string(),
                actual_hash: Some("bbbbbbbbbbbbbbbb".to_string()),
                sources: vec!["src/index.ts".to_string()],
                command: None,
            },
        );
        graph.add_node(FileNode {
            file_id: id,
            path: RootRelativePath::new("dist/index.js"),
            annotations,
        });

        let affected = AffectedSet::compute(&[id], &graph, SelectionTask::default());
        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: Some(&affected),
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GeneratedPlugin::new();
        let projection = plugin.affected_projection(&ctx).unwrap();
        assert!(projection.is_some());

        let json = serde_json::to_value(&*projection.unwrap()).unwrap();
        assert_eq!(json["stale"].as_array().unwrap().len(), 1);
        assert_eq!(json["stale"][0]["dist"], "dist/index.js");
        assert_eq!(json["stale"][0]["expected_hash"], "aaaaaaaaaaaaaaaa");
        assert_eq!(json["stale"][0]["actual_hash"], "bbbbbbbbbbbbbbbb");
    }

    #[test]
    fn generated_plugin_affected_projection_none_without_affected() {
        let interner = Interner::new();
        let graph = ImportGraph::new();
        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: None,
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GeneratedPlugin::new();
        assert!(plugin.affected_projection(&ctx).unwrap().is_none());
    }

    #[test]
    fn generated_plugin_inspect_shows_all_nodes() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();

        // Add a fresh generated file
        let id = FileId::new(interner.intern("dist/fresh.js"));
        let mut annotations = Annotations::new();
        annotations.set(
            &GENERATED,
            &GeneratedAnnotation {
                stale: false,
                expected_hash: "aaaaaaaaaaaaaaaa".to_string(),
                actual_hash: Some("aaaaaaaaaaaaaaaa".to_string()),
                sources: vec!["src/index.ts".to_string()],
                command: None,
            },
        );
        graph.add_node(FileNode {
            file_id: id,
            path: RootRelativePath::new("dist/fresh.js"),
            annotations,
        });

        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: None, // no affected set for inspect
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
            changed_paths: &[],
        };

        let plugin = GeneratedPlugin::new();
        let projection = plugin.inspect_projection(&ctx);
        assert!(projection.is_some());

        let json = serde_json::to_value(&*projection.unwrap()).unwrap();
        assert_eq!(json["fresh"].as_array().unwrap().len(), 1);
    }
}
