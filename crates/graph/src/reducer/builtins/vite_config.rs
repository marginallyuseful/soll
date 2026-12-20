//! GraphReducer that wires vite config files into chunk nodes via directed edges.
//!
//! After [`BundlerReducer`] runs and materialises chunk nodes, this reducer
//! scans the graph for:
//!
//! - **Chunk nodes**: any [`FileNode`] carrying `CHUNK_KIND_KEY == "chunk"`.
//! - **Vite config nodes**: any [`FileNode`] carrying `VITE_CONFIG_KEY == "vite_config"`.
//!
//! For every (chunk, config) pair it adds a `FileEdge`:
//!
//! ```text
//! chunk ──Resolved──► vite.config.*
//! ```
//!
//! The forward edge encodes "the chunk depends on the vite config". The reverse
//! graph therefore reaches every chunk from `vite.config.*`, so the affected-set
//! BFS correctly marks all chunks as affected when the config changes.
//!
//! # Pipeline position
//!
//! Registered immediately after [`BundlerReducer`] in [`compose_pipeline`],
//! gated by `config.analysis.bundler`. It must run after `BundlerReducer`
//! so that chunk nodes already exist in the graph when this reducer inspects
//! annotations.
//!
//! # No-op conditions
//!
//! - When the graph contains no chunk nodes (annotated with [`CHUNK_KIND_KEY`]).
//! - When the graph contains no vite config nodes (annotated with [`VITE_CONFIG_KEY`]).
//!
//! Either empty set causes the reducer to return immediately without touching
//! the graph.
//!
//! [`BundlerReducer`]: crate::reducer::builtins::bundler::BundlerReducer
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use soll_core::FileId;
use soll_facts::custom::vite_config::{VITE_CONFIG_KEY, VITE_CONFIG_VALUE};

use crate::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// GraphReducer that adds `chunk → vite.config` edges to the import graph.
///
/// Reads [`CHUNK_KIND_KEY`] and [`VITE_CONFIG_KEY`] annotations from existing
/// graph nodes (set by [`BundlerReducer`] and [`ViteConfigCollector`]
/// respectively) and creates a [`FileEdge`] from every chunk to every vite
/// config file.
///
/// This is a pure annotation-based reducer: it does not read any files from
/// disk or the plugin store. All information it needs is already present in
/// the graph by the time it runs.
///
/// [`BundlerReducer`]: crate::reducer::builtins::bundler::BundlerReducer
/// [`ViteConfigCollector`]: soll_facts::custom::vite_config::ViteConfigCollector
#[derive(Debug)]
pub struct ViteConfigReducer;

impl ViteConfigReducer {
    /// Creates a new `ViteConfigReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ViteConfigReducer {
    /// Returns a new `ViteConfigReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for ViteConfigReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "ViteConfig"
    }

    /// Scan the graph for chunk and vite config nodes, then wire edges between them.
    ///
    /// Steps:
    /// 1. Collect all node IDs with `VITE_CONFIG_KEY == "vite_config"`.
    /// 2. Collect all node IDs with `CHUNK_KIND_KEY == "chunk"`.
    /// 3. Return immediately (no-op) when either list is empty.
    /// 4. For each (chunk, config) pair add a `FileEdge` with
    ///    `kind: Resolved`, `is_type_only: false`, `symbol_flow: None`.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Collect vite config node IDs.
        let config_ids: Vec<FileId> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| n.annotations.get(&VITE_CONFIG_KEY).as_deref() == Some(VITE_CONFIG_VALUE))
            .map(|n| n.file_id)
            .collect();

        // Step 2: Collect chunk node IDs.
        let chunk_ids: Vec<FileId> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| n.annotations.get(&CHUNK_KIND_KEY).as_deref() == Some(CHUNK_KIND_VALUE))
            .map(|n| n.file_id)
            .collect();

        // Step 3: No-op when either set is empty — nothing to wire.
        if config_ids.is_empty() || chunk_ids.is_empty() {
            return;
        }

        // Step 4: Add chunk→config edges for every (chunk, config) pair.
        let mut edges_to_add: Vec<FileEdge> =
            Vec::with_capacity(chunk_ids.len() * config_ids.len());
        for chunk in &chunk_ids {
            for config in &config_ids {
                edges_to_add.push(FileEdge {
                    from: *chunk,
                    to: *config,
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
