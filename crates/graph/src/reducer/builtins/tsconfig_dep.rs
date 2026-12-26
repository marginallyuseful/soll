//! GraphReducer that wires tsconfig.json dependency edges into the import graph.
//!
//! Adds two kinds of edges:
//!
//! 1. **source_file → tsconfig.json**: Each source file gets an edge to its
//!    governing `tsconfig.json` (the nearest one found by walking up the
//!    directory tree). This ensures that changes to a `tsconfig.json` propagate
//!    through the affected-set BFS to all source files it governs.
//!
//! 2. **tsconfig.json → extends_target**: When a `tsconfig.json` has an
//!    `extends` field, an edge is added from the child to the parent tsconfig.
//!    Combined with source→tsconfig edges, this makes changes to a base
//!    tsconfig propagate to all source files in extending projects.
//!
//! # Tsconfig identification
//!
//! Tsconfig nodes are identified by the [`TSCONFIG_DEP_KEY`] annotation, which
//! is set by [`TsconfigDepCollector`] during fact extraction. Source file nodes
//! are all nodes that do **not** carry [`TSCONFIG_DEP_KEY`] or [`CHUNK_KIND_KEY`].
//!
//! # Pipeline position
//!
//! Registered after [`TsconfigPathsReducer`] in [`compose_pipeline`], in every
//! configuration. Shares the same [`TsconfigStore`] cache slot
//! in the [`ReducerCache`] so parsed tsconfig files are not re-read.
//!
//! [`TsconfigDepCollector`]: soll_facts::custom::tsconfig_dep::TsconfigDepCollector
//! [`TsconfigPathsReducer`]: super::tsconfig_paths::TsconfigPathsReducer
//! [`compose_pipeline`]: crate::compose::compose_pipeline
//! [`ReducerCache`]: crate::reducer::cache::ReducerCache

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use soll_core::path::{normalize_path, RootRelativePath};
use soll_core::FileId;
use soll_facts::custom::tsconfig_dep::{
    TSCONFIG_DEP_KEY, TSCONFIG_DEP_VALUE, TSCONFIG_EXTENDS_KEY,
};
use soll_resolver::ts_replay::TsReplay;
use soll_resolver::tsconfig::TsconfigStore;

use super::bundler::CHUNK_KIND_KEY;
use super::ts_replay::repo_snapshot;
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge};

/// GraphReducer that adds source→tsconfig and tsconfig→extends_target edges.
///
/// For each source file, discovers the governing `tsconfig.json` via
/// [`TsconfigStore::paths_for_file`] and adds a `Resolved` edge from the
/// source to the tsconfig node (if it exists in the graph). For each tsconfig
/// node with a [`TSCONFIG_EXTENDS_KEY`] annotation, resolves the extends path
/// and adds a `Resolved` edge to the target tsconfig node.
///
/// Uses the same [`TsconfigStore`] cache slot as [`TsconfigPathsReducer`],
/// so parsed tsconfig files are shared between the two reducers.
///
/// [`TsconfigPathsReducer`]: super::tsconfig_paths::TsconfigPathsReducer
#[derive(Debug)]
pub struct TsconfigDepReducer;

fn deleted_json_contents(root: &Path, ctx: &ReducerContext<'_>) -> Vec<(PathBuf, String)> {
    ctx.graph
        .nodes_by_path()
        .map(|n| n.path.as_str())
        .filter(|path| path.ends_with(".json") || Path::new(path).extension().is_none())
        .map(|path| root.join(path))
        .filter(|path| std::fs::symlink_metadata(path).is_err())
        .filter_map(|path| {
            let content = ctx.vfs.read_to_string(&path).ok()?;
            Some((path, content))
        })
        .collect()
}

impl TsconfigDepReducer {
    /// Creates a new `TsconfigDepReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TsconfigDepReducer {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for TsconfigDepReducer {
    fn name(&self) -> &str {
        "TsconfigDep"
    }

    /// Wire tsconfig dependency edges into the graph.
    ///
    /// Steps:
    /// 1. Retrieve or create a [`TsconfigStore`] from the reducer cache (same
    ///    slot as `TsconfigPathsReducer`).
    /// 2. Collect all tsconfig node IDs (nodes with [`TSCONFIG_DEP_KEY`]).
    /// 3. For each non-tsconfig, non-chunk source file node, look up its
    ///    governing tsconfig via the store and add a source→tsconfig edge.
    /// 4. For each tsconfig node with [`TSCONFIG_EXTENDS_KEY`], resolve the
    ///    extends target and add a tsconfig→target edge.
    /// 5. Persist the (possibly updated) store back into the cache.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Get or create the TsconfigStore from the cache.
        let store = ctx
            .reducer_cache
            .get::<TsconfigStore>()
            .cloned()
            .unwrap_or_default();

        // Step 2: Collect tsconfig node IDs and their paths for lookup.
        let tsconfig_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| n.annotations.get(&TSCONFIG_DEP_KEY).as_deref() == Some(TSCONFIG_DEP_VALUE))
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        // Early return if no tsconfig nodes exist — nothing to wire.
        if tsconfig_nodes.is_empty() {
            ctx.reducer_cache.insert(store);
            return;
        }

        // Build a lookup map from root-relative tsconfig path → FileId.
        let tsconfig_by_path: std::collections::HashMap<&str, FileId> = tsconfig_nodes
            .iter()
            .map(|(fid, path)| (path.as_str(), *fid))
            .collect();

        // Step 3: For each source file (not tsconfig, not chunk), find its
        // governing tsconfig and add source→tsconfig edge.
        let source_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes_by_path()
            .filter(|n| {
                // Skip tsconfig nodes.
                n.annotations.get(&TSCONFIG_DEP_KEY).is_none()
                    // Skip chunk nodes.
                    && n.annotations.get(&CHUNK_KIND_KEY).is_none()
            })
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        let mut edges_to_add: Vec<FileEdge> = Vec::new();

        for (source_fid, source_path) in &source_nodes {
            let abs_path = ctx.root.join(source_path);
            if let Some(tsconfig_paths) = store.paths_for_file(&abs_path, ctx.vfs) {
                // Convert the absolute tsconfig path to root-relative with forward slashes.
                if let Some(rel) =
                    RootRelativePath::from_absolute(&tsconfig_paths.tsconfig_path, ctx.root)
                {
                    if let Some(&tsconfig_fid) = tsconfig_by_path.get(rel.as_str()) {
                        edges_to_add.push(FileEdge {
                            from: *source_fid,
                            to: tsconfig_fid,
                            kind: EdgeKind::Resolved,
                            is_type_only: false,
                            symbol_flow: None,
                            raw_specifier: None,
                        });
                    }
                }
            }
        }

        // Step 4: For each tsconfig with extends, resolve and add edge.
        // Collect extends info separately to avoid borrowing issues.
        let extends_info: Vec<(FileId, String, String)> = tsconfig_nodes
            .iter()
            .filter_map(|(fid, path)| {
                let node = ctx.graph.node(*fid)?;
                let extends_raw: String = node.annotations.get(&TSCONFIG_EXTENDS_KEY)?;
                Some((*fid, path.clone(), extends_raw))
            })
            .collect();

        for (tsconfig_fid, tsconfig_path, extends_raw) in &extends_info {
            // Resolve the extends path relative to the tsconfig's directory.
            let tsconfig_abs = ctx.root.join(tsconfig_path);
            let tsconfig_dir = tsconfig_abs.parent().unwrap_or(ctx.root);
            let extends_abs = normalize_path(&tsconfig_dir.join(extends_raw));

            // Convert to root-relative and look up in the graph.
            if let Some(rel) = RootRelativePath::from_absolute(&extends_abs, ctx.root) {
                if let Some(&target_fid) = tsconfig_by_path.get(rel.as_str()) {
                    edges_to_add.push(FileEdge {
                        from: *tsconfig_fid,
                        to: target_fid,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                        raw_specifier: None,
                    });
                }
            }
        }

        if !extends_info.is_empty() {
            let root = ctx
                .root
                .canonicalize()
                .unwrap_or_else(|_| ctx.root.to_path_buf());
            let snapshot =
                repo_snapshot(&root, ctx).with_contents(deleted_json_contents(&root, ctx));
            if let Some(replay) = TsReplay::new(&root, ctx.topology, Arc::new(snapshot)) {
                let mut seen: HashSet<(FileId, FileId)> =
                    edges_to_add.iter().map(|e| (e.from, e.to)).collect();
                for (tsconfig_fid, tsconfig_path, _) in &extends_info {
                    for extended in replay.extended_configs(&root.join(tsconfig_path)) {
                        let Some(rel) = RootRelativePath::from_absolute(&extended, &root) else {
                            continue;
                        };
                        let target = FileId::from_root_relative(&rel, ctx.interner);
                        if target != *tsconfig_fid
                            && ctx.graph.node(target).is_some()
                            && seen.insert((*tsconfig_fid, target))
                        {
                            edges_to_add.push(FileEdge {
                                from: *tsconfig_fid,
                                to: target,
                                kind: EdgeKind::Resolved,
                                is_type_only: false,
                                symbol_flow: None,
                                raw_specifier: None,
                            });
                        }
                    }
                }
            }
        }

        // Add all collected edges to the graph.
        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }

        // Step 5: Persist the store back for the next rebuild / other reducers.
        ctx.reducer_cache.insert(store);
    }
}
