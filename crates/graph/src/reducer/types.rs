//! Shared types used by all reducers in the pipeline.
//!
//! [`SpecifierResolution`] is the result of a single specifier resolution attempt.
//! [`ReducerContext`] bundles mutable graph state with immutable facts and utilities
//! so reducers have a single parameter to thread through.

use std::path::Path;

use rustc_hash::FxHashSet;

use filescope_core::config::FilescopeConfig;
use filescope_core::{DiagnosticBag, FileId, Interner, Vfs, WorkspaceTopology};
use filescope_facts::types::FactsMap;
use filescope_resolver::extension_probing::ExtensionIndex;

use crate::reducer::cache::ReducerCache;
use crate::types::ImportGraph;

/// Declares how a specifier reducer's resolution results can be cached
/// across runs.
///
/// Reducers whose results depend only on the importing file and the file
/// set can safely be cached file-locally — invalidated only when the
/// importing file changes. Reducers that may read other files' content or
/// out-of-band data (tsconfig, lockfiles, topology) must declare `Global`
/// so the cache discards all their results when any file changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheScope {
    /// Resolution depends only on `(from_file, specifier, file_set)`.
    ///
    /// Cached results survive when other files change. Invalidated when
    /// the importing file's facts change or the file set changes.
    FileLocal,
    /// Resolution depends on workspace topology or config but not on source
    /// file contents.
    ///
    /// Cached results survive source-only changes as long as the topology
    /// invalidation key is unchanged. Refined invalidation logic is added in
    /// CACHE-010; for now these entries are treated the same as `Global`.
    TopologyDependent,
    /// Resolution may depend on other files' content or out-of-band data.
    ///
    /// All cached results are discarded when any file changes.
    Global,
}

/// Result of attempting to resolve a single import specifier.
///
/// Returned by [`super::traits::SpecifierReducer::resolve_specifier`].
/// The pipeline tries each reducer in order; the first non-[`Skip`] result wins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecifierResolution {
    /// Resolved to a source file in the workspace.
    Resolved {
        /// Interned file ID of the resolved target.
        file_id: FileId,
    },
    /// Resolved to an external (third-party) package.
    External {
        /// Package name (e.g. `"react"`, `"@scope/pkg"`).
        package_name: String,
    },
    /// Could not be resolved by any reducer.
    Unresolved,
    /// This reducer does not handle this specifier; pass to the next one.
    Skip,
}

/// Shared context passed to all reducers during pipeline execution.
///
/// Bundles mutable references to the graph and interner with immutable
/// references to facts, filesystem, workspace topology, and diagnostics.
/// Reducers receive this as their sole parameter, keeping signatures uniform.
pub struct ReducerContext<'a> {
    /// The import graph being built. Reducers add edges, modify nodes, etc.
    pub graph: &'a mut ImportGraph,
    /// Extracted per-file facts. Immutable during pipeline execution.
    pub facts: &'a FactsMap,
    /// String interner for interning new paths/specifiers discovered during reduction.
    pub interner: &'a mut Interner,
    /// Virtual filesystem for reading files during resolution.
    pub vfs: &'a dyn Vfs,
    /// Absolute path to the workspace root.
    pub root: &'a Path,
    /// Sink for non-fatal errors encountered during reduction.
    pub diagnostics: &'a mut DiagnosticBag,
    /// Workspace package topology for resolving bare specifiers.
    pub topology: &'a WorkspaceTopology,
    /// Optional pre-built set of all known file paths in the workspace.
    ///
    /// When `Some`, extension-probing reducers use O(1) set membership
    /// tests instead of per-path VFS stat calls. Built from the discovery
    /// snapshot in the CLI and passed through the pipeline via
    /// [`FactsPipelineBuilder::build`]. `None` in tests or contexts where
    /// the file set is not available.
    pub file_set: Option<&'a FxHashSet<String>>,
    /// Optional pre-built extension resolution index.
    ///
    /// When `Some`, extension-probing reducers resolve specifiers via a
    /// single O(1) hash lookup instead of up to 5 sequential probes into
    /// `file_set`. Built from the file set via [`build_extension_index`]
    /// and passed through the pipeline via [`FactsPipelineBuilder::build`].
    /// `None` in tests or contexts where the index is not available; the
    /// reducer falls back to `file_set` or VFS probing.
    pub extension_index: Option<&'a ExtensionIndex>,
    /// Pipeline configuration for provision-available diagnostics.
    ///
    /// When set, the pipeline can emit informational diagnostics when it
    /// encounters patterns that a disabled provision would handle better.
    /// `None` in tests or contexts where config is not available.
    pub config: Option<&'a FilescopeConfig>,
    /// Cross-rebuild persistent cache for reducers.
    ///
    /// Each reducer stores and retrieves its own typed data via [`ReducerCache`].
    /// The cache provides type-safe, isolated storage keyed by `TypeId`, so
    /// reducers cannot interfere with each other. Lives outside the pipeline
    /// so it survives across incremental rebuilds in watch mode.
    pub reducer_cache: &'a mut ReducerCache,
}
