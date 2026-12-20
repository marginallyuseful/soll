//! Core trait and supporting types for the plugin system.
//!
//! [`Plugin`] is the extension point that groups related fact collectors,
//! reducers, and optional CLI projections into a single cohesive unit.

use std::collections::HashSet;
use std::path::Path;

use soll_core::{FileId, Interner};
use soll_facts::custom::traits::FactCollector;
use soll_facts::types::FactsMap;
use soll_graph::affected::AffectedSet;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::types::ImportGraph;

/// A configurable feature within a plugin.
///
/// Each plugin declares zero or more features that can be individually
/// toggled via `soll.toml`. Features map to specific collectors or reducers
/// within the plugin.
#[derive(Debug, Clone)]
pub struct PluginFeature {
    /// Kebab-case name (e.g., "mock-detection").
    pub name: String,
    /// Human-readable description for diagnostics and docs.
    pub description: String,
    /// Whether this feature is enabled by default.
    pub default_enabled: bool,
}

/// When a plugin's specifier reducer should run relative to core reducers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReducerPhase {
    /// Before ExactMatchReducer -- for language-specific resolvers (Kotlin, PHP, Rust, GHA).
    Early,
    /// After ExactMatch but before Workspace/TsconfigPaths -- for framework aliases (VitestAlias).
    Late,
}

/// Read-only context passed to projection functions.
///
/// Bundles the fully-built graph, optional affected set, facts, and interner
/// so projection functions can produce plugin-specific output without
/// re-running the pipeline.
pub struct ProjectionContext<'a> {
    /// The fully-built import graph.
    pub graph: &'a ImportGraph,
    /// The computed affected set (present for `affected` projections).
    pub affected: Option<&'a AffectedSet>,
    /// Per-file facts.
    pub facts: &'a FactsMap,
    /// String interner for resolving FileId/SymbolId to strings.
    pub interner: &'a Interner,
    /// The file being inspected (present for `inspect` projections).
    pub inspected_file: Option<FileId>,
    /// Workspace root path.
    pub root: &'a Path,
    /// Root-relative paths of the changed files. A deleted file is in this list and has no node.
    pub changed_paths: &'a [String],
}

/// A compile-time plugin that groups related fact collectors, reducers,
/// and optional CLI projections into a single cohesive unit.
///
/// Plugins are registered with a [`super::registry::PluginRegistry`] at
/// pipeline construction time. The registry collects all components from
/// enabled plugins and assembles the fact collector registry and reducer
/// pipeline.
pub trait Plugin: Send + Sync + std::fmt::Debug {
    /// Unique kebab-case identifier used in config and CLI (e.g., "jest", "gha").
    fn name(&self) -> &str;

    /// Fact collectors this plugin contributes.
    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>>;

    /// Specifier reducers this plugin contributes, each with a phase.
    fn specifier_reducers(
        &self,
        enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)>;

    /// Graph reducers this plugin contributes.
    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>>;

    /// Enrichment reducers this plugin contributes.
    fn enrichment_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>>;

    /// Plugin-specific projection for `soll affected <plugin>`.
    fn affected_projection(
        &self,
        _ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        None
    }

    /// Like [`Plugin::affected_projection`], with a message for a failure of the projection.
    ///
    /// `soll check` and `soll affected <plugin>` call this method. The default
    /// wraps `affected_projection`. A plugin overrides it when its projection
    /// can fail, for example on a baseline file that does not parse.
    fn try_affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Result<Option<Box<dyn erased_serde::Serialize>>, String> {
        Ok(self.affected_projection(ctx))
    }

    /// Plugin-specific projection for `soll inspect <plugin>`.
    fn inspect_projection(
        &self,
        _ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        None
    }

    /// Declares configurable features within this plugin.
    fn features(&self) -> Vec<PluginFeature> {
        vec![]
    }

    /// Returns `true` when the plugin, as configured, lets the graph edges of
    /// a file depend on the content of another file.
    ///
    /// The cached graph of HEAD cannot answer for an edited file when such a
    /// plugin is active, for example a plugin that derives the edges of a
    /// generated output from its sources. The default is `false`.
    fn reads_other_files(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_feature_default_enabled() {
        let feature = PluginFeature {
            name: "mock-detection".to_string(),
            description: "Detect mock calls".to_string(),
            default_enabled: true,
        };
        assert_eq!(feature.name, "mock-detection");
        assert!(feature.default_enabled);
    }
}
