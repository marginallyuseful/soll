//! GraphReducer that materializes browser-test plugin data into the import graph.
//!
//! The `@soll/playwright` (or compatible) browser-test plugin writes a
//! [`PluginSnapshot`] to `.git/soll/plugins/browser-test/data` after each test
//! run. This reducer reads that snapshot and adds:
//!
//! - A `FileEdge` (Resolved, not type-only) per [`PluginEdge`] from each test
//!   file to the chunk node it exercised.
//! - Auto-creates a `FileNode` for any test file that is not yet in the graph.
//!
//! Unlike [`BundlerReducer`], this reducer does **not** add chunk nodes —
//! chunk nodes are the responsibility of [`BundlerReducer`], which must run
//! first. Any edge whose target chunk node is absent from the graph is silently
//! skipped (stale snapshot data from a previous build layout).
//!
//! When no snapshot file exists (first run or after cache eviction), the reducer
//! is a no-op and the graph is left unchanged.
//!
//! # Pipeline position
//!
//! Must run **after** [`BundlerReducer`] so that chunk nodes already exist when
//! edge targets are validated. Pipeline ordering is enforced in `compose_pipeline`.
//!
//! # Data flow
//!
//! ```text
//! src/utils.ts  ←──(chunk→source)──  .soll/chunks/utils.js  ←──(test→chunk)──  utils.test.ts
//! ```
//!
//! With all three edges in place, `getAffectedFiles` naturally traverses the
//! full chain and finds `utils.test.ts` when `src/utils.ts` changes.
//!
//! [`BundlerReducer`]: crate::reducer::builtins::bundler::BundlerReducer
//! [`compose_pipeline`]: crate::compose::compose_pipeline

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_store::plugin_store::{read_snapshot, BROWSER_TEST_SNAPSHOT};

use crate::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use crate::reducer::traits::GraphReducer;
use crate::reducer::types::ReducerContext;
use crate::types::{EdgeKind, FileEdge, FileNode};

/// GraphReducer that reads the browser-test plugin snapshot and adds test→chunk
/// edges to the import graph.
///
/// Reads the snapshot from `<git-common-dir>/soll/plugins/browser-test/data`
/// (via [`read_snapshot`]). When the snapshot is absent, the reducer is a no-op.
/// Edges targeting chunk nodes that no longer exist in the graph are silently
/// discarded; test file nodes that are not yet in the graph are auto-created.
#[derive(Debug)]
pub struct BrowserTestReducer;

impl BrowserTestReducer {
    /// Creates a new `BrowserTestReducer`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for BrowserTestReducer {
    /// Returns a new `BrowserTestReducer`.
    fn default() -> Self {
        Self::new()
    }
}

impl GraphReducer for BrowserTestReducer {
    /// Returns the human-readable name of this reducer.
    fn name(&self) -> &str {
        "BrowserTest"
    }

    fn input_snapshots(&self) -> &'static [&'static str] {
        &[BROWSER_TEST_SNAPSHOT]
    }

    /// Read the browser-test plugin snapshot and apply it to the graph.
    ///
    /// Steps:
    ///
    /// 1. Read the snapshot from the plugin store using `ctx.root`.
    ///    If absent, return immediately (no-op).
    /// 2. For each `PluginEdge`: look up the target chunk path in the
    ///    interner. If the chunk node does not exist in the graph, skip
    ///    the edge silently (stale data). Otherwise auto-create a
    ///    `FileNode` for the test file if absent, then add a `FileEdge`
    ///    (Resolved, not type-only) from test → chunk.
    fn reduce(&self, ctx: &mut ReducerContext<'_>) {
        // Step 1: Read snapshot. A missing file is a valid first-run state.
        let snapshot = match read_snapshot(ctx.root, BROWSER_TEST_SNAPSHOT) {
            Ok(Some(s)) => s,
            Ok(None) => return,
            Err(_) => return,
        };

        // Step 2: Process each edge, validating chunk target existence.
        let mut edges_to_add: Vec<FileEdge> = Vec::new();
        let mut test_nodes_to_create: Vec<(FileId, RootRelativePath)> = Vec::new();

        for plugin_edge in &snapshot.edges {
            // Only emit the edge when the target chunk is already in the graph.
            // This guards against stale snapshot data produced by a previous
            // build that used a different chunk layout.
            let to_sym = match ctx.interner.lookup(&plugin_edge.to) {
                Some(sym) => sym,
                None => continue,
            };
            let to_fid = FileId::new(to_sym);

            // Verify the chunk node actually exists in the graph (not just interned).
            // A path can be interned without having a corresponding node if it
            // appeared in a previous snapshot that was later replaced.
            let chunk_node = match ctx.graph.node(to_fid) {
                Some(n) => n,
                None => continue,
            };

            // Double-check: only accept edges targeting actual chunk nodes to
            // avoid accidentally treating regular source files as chunks when
            // their path happens to match a snapshot entry.
            if chunk_node.annotations.get(&CHUNK_KIND_KEY).as_deref() != Some(CHUNK_KIND_VALUE) {
                continue;
            }

            // Intern the test file path and auto-create its node if absent.
            let from_sym = ctx.interner.intern(&plugin_edge.from);
            let from_fid = FileId::new(from_sym);

            if ctx.graph.node(from_fid).is_none() {
                test_nodes_to_create.push((from_fid, RootRelativePath::new(&plugin_edge.from)));
            }

            edges_to_add.push(FileEdge {
                from: from_fid,
                to: to_fid,
                kind: EdgeKind::Resolved,
                is_type_only: false,
                symbol_flow: None,
                raw_specifier: None,
            });
        }

        // Create missing test nodes before adding edges so the graph stays consistent.
        for (fid, path) in test_nodes_to_create {
            ctx.graph.add_node(FileNode {
                file_id: fid,
                path,
                annotations: Annotations::new(),
            });
        }

        for edge in edges_to_add {
            ctx.graph.add_edge(edge);
        }
    }
}
