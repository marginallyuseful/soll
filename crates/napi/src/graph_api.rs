//! napi-exported class for graph construction and querying.
//!
//! Exposes a `Soll` class that holds the built import graph and
//! provides methods for querying affected files.
//! Each instance is self-contained with no module-level state.
//!
//! The inner pure-Rust struct [`SollInner`] is also accessible
//! for unit testing without the napi runtime. The `#[napi]` wrapper
//! is excluded from test builds (`#[cfg(not(test))]`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustc_hash::FxHashSet;
use soll_core::annotations::{Annotation, Annotations, TypeTag};
use soll_core::config::SollConfig;
use soll_core::path::WorkspacePath;
#[cfg(not(test))]
use soll_core::vfs::OsFs;
use soll_core::vfs::Vfs;
use soll_core::workspace::WorkspaceTopology;
use soll_core::{DiagnosticBag, FileId};
#[cfg(not(test))]
use soll_discovery::GitSourceDiscovery;
use soll_discovery::SourceSnapshot;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::FactsMap;
use soll_graph::compose::{compose_pipeline, PluginReducers};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::pipeline::Pipeline;
use soll_graph::reducer::types::{ReducerContext, SpecifierResolution};
use soll_graph::types::{FileEdge, FileNode};
use soll_graph::ImportGraph;
use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::parser::parser_for_path;
use soll_lockfile::types::PackageCompositeHash;
use soll_parser::types::ExportKind;
use soll_plugin::builtins::generated::comment_syntax::CommentSyntax;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::header::{parse_header, replace_or_prepend_header};
use soll_plugin::builtins::generated::input_hash::compute_input_hash;
use soll_resolver::extension_probing::{build_extension_index, ExtensionIndex};
use soll_store::git_cache::GitCache;
use soll_store::plugin_store::{
    PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};
use soll_store::traits::BlobCache;
#[cfg(not(test))]
use soll_store::types::CachedAnnotation;

use crate::conversions::{
    diagnostics_to_js, JsAffectedFile, JsAffectedResult, JsAnnotation, JsExportRecord,
    JsFileFactsEntry, JsGraphResult, JsResolvedImport,
};

/// Input for graph construction, used by both the napi wrapper and tests.
pub struct BuildGraphInput {
    /// Workspace root directory (absolute path).
    pub root: String,
    /// Explicit list of file paths to include in the graph.
    /// When empty, files are discovered automatically via git.
    pub files: Vec<String>,
    /// Base ref for change detection (e.g., "main", "HEAD~1").
    /// When provided, the discovery layer computes changed files.
    pub base_ref: Option<String>,
    /// Optional pipeline configuration.
    ///
    /// When `Some`, this config controls which reducers and collectors are
    /// active. When `None`, [`SollConfig::load_or_default`] is used
    /// to auto-load from `soll.toml` at the workspace root.
    pub config: Option<SollConfig>,
}

/// Instance-based graph state holding the build result and workspace root.
///
/// Created by [`SollInner::build`], then queried via the
/// `get_affected_*` methods. No module-level state is involved.
///
/// The intermediate products (`config`, `topology`, `file_set`,
/// `extension_index`, `snapshot`) are retained so a future `rebuild()`
/// method can reuse them without repeating discovery or topology work.
/// The `cache` and `reducer_cache` fields persist across rebuilds to
/// enable incremental parse avoidance.
pub struct SollInner {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root used for this build.
    root: PathBuf,
    /// The resolved pipeline configuration used for this build.
    pub config: SollConfig,
    /// Workspace topology (package manifest graph) derived during this build.
    pub topology: WorkspaceTopology,
    /// Root-relative paths of all discovered source files, keyed by their
    /// normalised forward-slash string (e.g. `"src/index.ts"`).
    pub file_set: FxHashSet<String>,
    /// Pre-built reverse index mapping extensionless stems and JS-remap keys
    /// to resolved file paths, enabling O(1) extension-probe lookups.
    pub extension_index: ExtensionIndex,
    /// Discovery snapshot produced during the initial build, containing all
    /// discovered file paths and optional change-detection metadata.
    pub snapshot: SourceSnapshot,
    /// On-disk facts cache for three-tier parse avoidance across invocations.
    ///
    /// Cross-rebuild persistent cache for reducers.
    ///
    /// Allocated once in [`build`] and reused by every [`rebuild`] call so that
    /// reducers can accumulate state across incremental updates (e.g. caching
    /// resolved topology lookups). Creating a fresh `ReducerCache` on each
    /// rebuild would defeat the purpose.
    reducer_cache: ReducerCache,
    /// Git-aware cache for blob lookups and manifest support.
    ///
    /// Opened once during build, reused across rebuilds to provide
    /// content-addressed parse avoidance via the [`BlobCache`] trait.
    git_cache: Option<Arc<GitCache>>,
}

/// Parsed header data returned by [`SollInner::get_generated_header`].
///
/// Contains the same information as [`JsParsedHeader`] but without napi
/// decoration, so it can be used in unit tests without the napi runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedHeaderData {
    /// Root-relative source paths from `@soll-source` lines.
    pub sources: Vec<String>,
    /// Hex hash from the `@soll-hash` line, or `None` if absent.
    pub hash: Option<String>,
}

/// Maps the booleans on an [`ImportRecord`] (or its cached mirror) and the resolved
/// outcome to the discriminant string surfaced through the JS `kind` field.
///
/// The classification is intentionally narrow: side-effect imports take precedence
/// because they have no bindings, dynamic imports next, then type-only, and finally
/// the resolution-derived label (`resolved` / `external` / `unresolved`).
fn import_kind_str(
    is_side_effect: bool,
    is_dynamic: bool,
    is_type_only: bool,
    resolution: &SpecifierResolution,
) -> &'static str {
    if is_side_effect {
        "side_effect"
    } else if is_dynamic {
        "dynamic"
    } else if is_type_only {
        "type_only"
    } else {
        match resolution {
            SpecifierResolution::Resolved { .. } => "resolved",
            SpecifierResolution::External { .. } => "external",
            _ => "unresolved",
        }
    }
}

/// Splits a [`SpecifierResolution`] into the `(resolved_path, external_package)`
/// pair surfaced through the JS shape.
///
/// Resolved imports populate `resolved_path` only; external imports populate
/// `external_package` only; unresolved or skipped imports leave both `None`.
fn resolution_to_path_and_package(
    resolution: &SpecifierResolution,
    interner: &soll_core::Interner,
) -> (Option<String>, Option<String>) {
    match resolution {
        SpecifierResolution::Resolved { file_id } => {
            let path = interner.get(file_id.0).map(|s| s.to_owned());
            (path, None)
        }
        SpecifierResolution::External { package_name } => (None, Some(package_name.clone())),
        _ => (None, None),
    }
}

/// Converts a parser-produced [`ExportRecord`] into its JS-facing mirror.
///
/// Resolves interned `ModuleSpecifier`/`SymbolId` ids back to strings via the
/// per-build interner.
///
/// [`ExportRecord`]: soll_parser::types::ExportRecord
fn export_record_to_js(
    exp: &soll_parser::types::ExportRecord,
    interner: &soll_core::Interner,
) -> JsExportRecord {
    let (kind_str, source) = match &exp.kind {
        ExportKind::Named => ("named", None),
        ExportKind::Default => ("default", None),
        ExportKind::ReExportNamed { source } => (
            "re_export_named",
            Some(interner.resolve(source.0).to_owned()),
        ),
        ExportKind::ReExportWildcard { source } => (
            "re_export_wildcard",
            Some(interner.resolve(source.0).to_owned()),
        ),
        ExportKind::ReExportNamespace { source, .. } => (
            "re_export_namespace",
            Some(interner.resolve(source.0).to_owned()),
        ),
    };
    JsExportRecord {
        kind: kind_str.to_owned(),
        names: exp
            .names
            .iter()
            .map(|n| interner.resolve(n.exported.0).to_owned())
            .collect(),
        source,
        is_type_only: exp.is_type_only,
    }
}

impl SollInner {
    /// Builds the import graph and returns a new instance holding the result.
    ///
    /// Delegates to [`CachedGraphBuilder`] for full multi-tier caching support
    /// (manifest resolution, blob cache, graph cache, topology cache, resolution
    /// cache, extension index cache, and interner seeding). On warm builds where
    /// a CLI-written manifest exists, build time drops dramatically.
    ///
    /// When `input.files` is non-empty, those files are used directly.
    /// When empty, files are discovered automatically via git.
    /// The `vfs` parameter controls filesystem access for the graph
    /// pipeline (discovery always uses the real filesystem).
    ///
    /// Cache creation is best-effort: if [`GitCache::open`] fails (e.g.
    /// when using [`MemoryFs`] in tests), the pipeline runs without a cache.
    pub fn build(input: BuildGraphInput, vfs: &dyn Vfs) -> (Self, JsGraphResult) {
        let root = PathBuf::from(&input.root);

        // Use provided config, or fall back to loading from soll.toml / default.
        let config = input
            .config
            .unwrap_or_else(|| SollConfig::load_or_default(&root, vfs));

        let git_cache = GitCache::open(&root).map(Arc::new);

        let mut builder =
            soll_graph::cached_builder::CachedGraphBuilder::new(&root, config.clone())
                .with_manifest_write(true)
                .with_oid_snapshot(true)
                .with_source_hash(env!("SOLL_SOURCE_HASH").to_owned());

        if let Some(ref gc) = git_cache {
            builder = builder.with_git_cache(Arc::clone(gc));
        }

        if !input.files.is_empty() {
            builder = builder.with_files(input.files.iter().map(PathBuf::from).collect());
        }

        if let Some(base) = input.base_ref {
            builder = builder.with_base_ref(base);
        }

        let mut reducer_cache = ReducerCache::new();

        let cached_result = builder.build(vfs, &mut reducer_cache).unwrap_or_else(|e| {
            eprintln!("soll: graph build failed: {e}");
            soll_graph::cached_builder::CachedBuildResult::empty(&root)
        });

        // Wait for background cache flush so the manifest is persisted before
        // returning control to the JS caller.
        if let Some(handle) = cached_result.flush_handle {
            let _ = handle.join();
        }

        let file_count = cached_result.result.graph.node_count() as u32;
        let edge_count = cached_result.result.graph.edge_count() as u32;
        let diagnostics = diagnostics_to_js(&cached_result.result.diagnostics);

        let js_result = JsGraphResult {
            file_count,
            edge_count,
            diagnostics,
        };

        let inner = Self {
            result: cached_result.result,
            root,
            config,
            topology: cached_result.topology,
            file_set: cached_result.file_set,
            extension_index: cached_result.extension_index,
            snapshot: cached_result.snapshot,
            reducer_cache,
            git_cache,
        };
        (inner, js_result)
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Changed file paths may be absolute or root-relative. Absolute paths
    /// are converted to root-relative before looking up in the interner,
    /// because FileIds are interned with root-relative keys.
    pub fn get_affected_files(&self, changed_files: &[String]) -> JsAffectedResult {
        let changed_ids: Vec<soll_core::FileId> = changed_files
            .iter()
            .filter_map(|path| {
                let ws = WorkspacePath::from_input(path, &self.root);
                self.result
                    .interner
                    .lookup(ws.as_rel_str())
                    .map(soll_core::FileId::new)
            })
            .collect();

        let affected = soll_graph::affected::AffectedSet::compute(&changed_ids, &self.result.graph);

        let affected_files: Vec<JsAffectedFile> = affected
            .all_files()
            .iter()
            .filter_map(|&id| self.result.graph.node(id))
            .map(|node| {
                let annotations = node
                    .annotations
                    .raw_entries()
                    .iter()
                    .map(|entry| JsAnnotation {
                        key: entry.key.clone(),
                        value: entry.value.clone(),
                    })
                    .collect();
                JsAffectedFile {
                    path: node.path.as_str().to_owned(),
                    annotations,
                }
            })
            .collect();

        JsAffectedResult {
            affected_files,
            diagnostics: diagnostics_to_js(&self.result.diagnostics),
        }
    }

    /// Returns current graph build statistics.
    ///
    /// Convenience accessor for tests that need to inspect graph state
    /// without going through the napi wrapper.
    pub fn get_graph_result(&self) -> JsGraphResult {
        JsGraphResult {
            file_count: self.result.graph.node_count() as u32,
            edge_count: self.result.graph.edge_count() as u32,
            diagnostics: diagnostics_to_js(&self.result.diagnostics),
        }
    }

    /// Rebuilds the graph after file changes.
    ///
    /// Updates `file_set` and `extension_index` for added/removed files,
    /// then re-runs the pipeline with warm caches. Content-addressing in
    /// the facts cache ensures only changed files are re-parsed. The
    /// `reducer_cache` is reused across rebuilds so reducers retain
    /// accumulated state from previous runs.
    ///
    /// `changed_files` are root-relative paths of files that were modified,
    /// added, or deleted.
    pub fn rebuild(&mut self, changed_files: Vec<PathBuf>, vfs: &dyn Vfs) -> JsGraphResult {
        // Update file_set: remove files that no longer exist, add new ones.
        // Changed files may be absolute or root-relative — `WorkspacePath`
        // normalises to root-relative for file_set operations; the original
        // PathBuf is still used for VFS existence checks since the VFS may
        // accept either form.
        for path in &changed_files {
            let path_str = path.to_string_lossy();
            let rel_key = WorkspacePath::from_input(&path_str, &self.root)
                .into_rel()
                .as_str()
                .to_owned();

            if !vfs.is_file(path) {
                // File was deleted — remove from file_set
                self.file_set.remove(&rel_key);
            } else if !self.file_set.contains(&rel_key) {
                // New file — add to file_set
                self.file_set.insert(rel_key);
            }
        }

        // Rebuild extension index from updated file_set
        self.extension_index = build_extension_index(&self.file_set);

        // Derive updated file list from file_set
        let files: Vec<PathBuf> = self
            .file_set
            .iter()
            .map(|rel| self.root.join(rel))
            .collect();

        // Re-run pipeline with cached config/topology, updated file_set/extension_index,
        // reusing the persistent cache and reducer_cache.
        // cache_validator = None (content-addressing handles invalidation).
        let builder = FactsPipelineBuilder::new().with_config(self.config.clone());

        let input = PipelineInput {
            files: &files,
            root: &self.root,
            topology: &self.topology,
            vfs,
            file_set: Some(&self.file_set),
            extension_index: Some(&self.extension_index),
            cache_validator: None,
            index_sizes: None,
            blob_cache: self
                .git_cache
                .as_ref()
                .map(|gc| gc.as_ref() as &dyn BlobCache),
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = builder.build(&input, &mut self.reducer_cache);

        let js_result = JsGraphResult {
            file_count: result.graph.node_count() as u32,
            edge_count: result.graph.edge_count() as u32,
            diagnostics: diagnostics_to_js(&result.diagnostics),
        };

        self.result = result;
        js_result
    }

    /// Returns all file paths in the graph.
    pub fn get_files(&self) -> Vec<String> {
        self.result
            .graph
            .nodes()
            .map(|n| n.path.as_str().to_owned())
            .collect()
    }

    /// Returns all file paths identified as test entry points.
    ///
    /// A file is a test entry point if it has an import edge to a node
    /// annotated with `"bun_config"` (placed by `BunConfigReducer`).
    /// Used by the `@soll/bun` preload script to distinguish test files
    /// from non-test dependencies that happen to match test patterns.
    pub fn get_test_files(&self) -> Vec<String> {
        // Find all config node IDs (nodes with "bun_config" annotation).
        let config_ids: FxHashSet<FileId> = self
            .result
            .graph
            .nodes()
            .filter(|n| {
                n.annotations
                    .has(&soll_facts::custom::bun_config::BUN_CONFIG)
            })
            .map(|n| n.file_id)
            .collect();

        if config_ids.is_empty() {
            return Vec::new();
        }

        // A file is a test file if it has an edge TO a config node.
        self.result
            .graph
            .nodes()
            .filter(|n| {
                !config_ids.contains(&n.file_id)
                    && self
                        .result
                        .graph
                        .imports(n.file_id)
                        .any(|e| config_ids.contains(&e.to))
            })
            .map(|n| n.path.as_str().to_owned())
            .collect()
    }

    /// Return resolved import/export facts for each path in `paths`.
    ///
    /// `paths` may be absolute or root-relative. The result is parallel to the
    /// input: index N of the result corresponds to index N of `paths`.
    ///
    /// Each file is freshly parsed and resolved on every call — there is no
    /// cache fast-path. Resolution uses the instance's topology, file-set,
    /// extension index, and config so behaviour matches the live build.
    ///
    /// Files that do not exist on disk are returned as `{ status: "not_found" }`
    /// rather than causing an error. The graph is never mutated.
    ///
    /// **Limitation:** the pipeline is composed with [`PluginReducers::empty()`],
    /// so plugin-contributed reducers (Kotlin, PHP, Rust, GHA, framework
    /// aliases) are not active. Non-TS/TSX files therefore under-resolve.
    pub fn get_file_facts(&mut self, paths: &[String], vfs: &dyn Vfs) -> Vec<JsFileFactsEntry> {
        let pipeline = compose_pipeline(&self.config, PluginReducers::empty());
        let mut results = Vec::with_capacity(paths.len());
        for path in paths {
            let entry = self.extract_fresh(path, vfs, &pipeline);
            results.push(entry);
        }
        results
    }

    fn extract_fresh(
        &mut self,
        path: &str,
        vfs: &dyn Vfs,
        pipeline: &Pipeline,
    ) -> JsFileFactsEntry {
        // Match the convention used by `get_affected_files`: callers pass
        // absolute or root-relative paths. `WorkspacePath::from_input` accepts
        // either form and exposes both (`as_rel_str` for interner lookups,
        // `to_abs` for VFS reads) without making the caller juggle root.
        let ws = WorkspacePath::from_input(path, &self.root);
        let abs_path = ws.to_abs();
        let rel_path = ws.as_rel_str().to_owned();

        if vfs.read(&abs_path).is_err() {
            return JsFileFactsEntry {
                status: "not_found".to_string(),
                path: rel_path,
                imports: vec![],
                exports: vec![],
                annotations: vec![],
                diagnostics: vec![],
            };
        }

        let file_id = FileId::from_root_relative(ws.as_rel(), &mut self.result.interner);

        let mut diagnostics = DiagnosticBag::new();
        // Use the same default collectors the live build uses so dynamic
        // `import()` calls, test wiring, etc. are surfaced consistently.
        let registry = FactCollectorRegistry::new().with_defaults();

        let fact = match extract_file_fact(
            &abs_path,
            &self.root,
            file_id,
            &mut self.result.interner,
            vfs,
            &mut diagnostics,
            &registry,
        ) {
            Some(f) => f,
            None => {
                return JsFileFactsEntry {
                    status: "not_found".to_string(),
                    path: rel_path,
                    imports: vec![],
                    exports: vec![],
                    annotations: vec![],
                    diagnostics: diagnostics_to_js(&diagnostics),
                };
            }
        };

        let exports = fact
            .parsed
            .exports
            .iter()
            .map(|e| export_record_to_js(e, &self.result.interner))
            .collect();
        let annotations = fact
            .annotations
            .raw_entries()
            .iter()
            .map(|a| JsAnnotation {
                key: a.key.clone(),
                value: a.value.clone(),
            })
            .collect();

        // Reducers expect `from_file` in root-relative form (see
        // `Pipeline::execute_inner`). The temp graph is required by
        // `ReducerContext` but `resolve_specifier_for_file` only reads
        // the resolution result — no edges are added. Hoist the temp
        // allocations outside the per-import loop so files with many
        // imports don't pay an allocation per specifier.
        let from_file = std::path::PathBuf::from(&rel_path);
        let mut temp_graph = ImportGraph::new();
        let empty_facts = FactsMap::new();
        let mut imports = Vec::with_capacity(fact.parsed.imports.len());
        for imp in &fact.parsed.imports {
            let specifier = self.result.interner.resolve(imp.specifier.0).to_owned();
            let mut ctx = ReducerContext {
                graph: &mut temp_graph,
                facts: &empty_facts,
                interner: &mut self.result.interner,
                vfs,
                root: &self.root,
                diagnostics: &mut diagnostics,
                topology: &self.topology,
                file_set: Some(&self.file_set),
                extension_index: Some(&self.extension_index),
                config: Some(&self.config),
                reducer_cache: &mut self.reducer_cache,
            };
            let resolution = pipeline.resolve_specifier_for_file(&specifier, &from_file, &mut ctx);
            let (resolved_path, external_package) =
                resolution_to_path_and_package(&resolution, &self.result.interner);
            imports.push(JsResolvedImport {
                specifier,
                resolved_path,
                external_package,
                kind: import_kind_str(
                    imp.is_side_effect,
                    imp.is_dynamic,
                    imp.is_type_only,
                    &resolution,
                )
                .to_owned(),
                is_type_only: imp.is_type_only,
            });
        }

        JsFileFactsEntry {
            status: "ok".to_string(),
            path: rel_path,
            imports,
            exports,
            annotations,
            diagnostics: diagnostics_to_js(&diagnostics),
        }
    }

    /// Return resolved import/export facts for *every* file in the graph.
    ///
    /// `extras` is an optional list of additional file paths (absolute or
    /// root-relative) to force-include in the result. Each extra is checked
    /// for existence on disk via the VFS:
    /// - **Missing files** are silently dropped — pass a known-good path or
    ///   call `vfs.is_file` yourself first if you need to detect typos.
    /// - **Already-in-graph files** are no-ops.
    /// - **New files** trigger an internal [`SollInner::rebuild`], which
    ///   adds them to the file set and re-runs the pipeline. After a
    ///   successful add, subsequent `get_affected_files` calls also see
    ///   them — the graph is mutated.
    ///
    /// Always returns the full graph; callers that want a single file should
    /// filter the result on the JS side. Each entry has `status: "ok"` —
    /// the `not_found` arm of [`JsFileFactsEntry`] is unused here because
    /// missing extras are dropped before the graph walk.
    ///
    /// Per-entry `diagnostics` is empty in this method; the build's
    /// aggregate diagnostics live on `self.result.diagnostics` and are
    /// surfaced via [`SollInner::get_graph_result`]. This is the main
    /// behaviour difference from [`get_file_facts`].
    ///
    /// **Limitation:** the resolver re-runs with [`PluginReducers::empty()`],
    /// same as `get_file_facts`. Plugin-contributed reducers (Kotlin, PHP,
    /// Rust, GHA, framework aliases) are not active. The build itself uses
    /// the same empty plugin set in the napi binding today, so this is
    /// consistent with `get_affected_files`.
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
        vfs: &dyn Vfs,
    ) -> Vec<JsFileFactsEntry> {
        // Step 0: ensure parsed_files is populated.
        //
        // The cold/full build populates `result.parsed_files` with each
        // file's parsed imports/exports. The warm build (graph cache hit)
        // restores only the graph + interner — `parsed_files` is left
        // empty because the live graph doesn't need it. We do, so trigger
        // an empty rebuild that runs `FactsPipelineBuilder` (which
        // re-populates `parsed_files`). The per-file blob cache keeps
        // parser cost minimal on unchanged files.
        let needs_repopulate = self.result.parsed_files.is_empty() && !self.file_set.is_empty();
        if needs_repopulate {
            self.rebuild(Vec::new(), vfs);
        }

        // Step 1: handle extras. Filter to existing-on-disk paths that aren't
        // already in the graph, then trigger a single rebuild for the new ones.
        if let Some(extras) = extras {
            let new_paths: Vec<PathBuf> = extras
                .iter()
                .filter_map(|p| {
                    let ws = WorkspacePath::from_input(p, &self.root);
                    let abs = ws.to_abs();
                    if !vfs.is_file(&abs) {
                        return None; // nonexistent file — silently drop
                    }
                    if self.file_set.contains(ws.as_rel_str()) {
                        return None; // already in graph — no-op
                    }
                    Some(abs)
                })
                .collect();
            if !new_paths.is_empty() {
                self.rebuild(new_paths, vfs);
            }
        }

        // Step 2: first pass — collect everything that needs immutable
        // interner / graph borrows into owned data so the second pass can
        // take a mutable borrow on the interner for resolution.
        struct PreEntry {
            rel_path: String,
            exports: Vec<JsExportRecord>,
            annotations: Vec<JsAnnotation>,
            // (specifier, is_side_effect, is_dynamic, is_type_only)
            import_specs: Vec<(String, bool, bool, bool)>,
        }

        let mut pre_entries: Vec<PreEntry> = self
            .result
            .parsed_files
            .iter()
            .filter_map(|(file_id, parsed)| {
                let node = self.result.graph.node(*file_id)?;
                let rel_path = node.path.as_str().to_owned();
                let exports = parsed
                    .exports
                    .iter()
                    .map(|e| export_record_to_js(e, &self.result.interner))
                    .collect();
                let annotations = node
                    .annotations
                    .raw_entries()
                    .iter()
                    .map(|a| JsAnnotation {
                        key: a.key.clone(),
                        value: a.value.clone(),
                    })
                    .collect();
                let import_specs = parsed
                    .imports
                    .iter()
                    .map(|imp| {
                        (
                            self.result.interner.resolve(imp.specifier.0).to_owned(),
                            imp.is_side_effect,
                            imp.is_dynamic,
                            imp.is_type_only,
                        )
                    })
                    .collect();
                Some(PreEntry {
                    rel_path,
                    exports,
                    annotations,
                    import_specs,
                })
            })
            .collect();

        // Sort by rel_path for stable output across calls (parsed_files is a
        // HashMap with arbitrary iteration order otherwise). O(N log N) on
        // node count — negligible compared to the resolution loop.
        pre_entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));

        // Step 3: second pass — resolve imports per file. Hoist the
        // ReducerContext temp allocations across all files; the temp graph
        // is never read by `resolve_specifier_for_file` (it only needs to
        // satisfy the ReducerContext shape) so reuse is safe.
        let pipeline = compose_pipeline(&self.config, PluginReducers::empty());
        let mut temp_graph = ImportGraph::new();
        let empty_facts = FactsMap::new();
        let mut diagnostics = DiagnosticBag::new();
        let mut entries = Vec::with_capacity(pre_entries.len());

        for pre in pre_entries {
            let from_file = std::path::PathBuf::from(&pre.rel_path);
            let mut imports = Vec::with_capacity(pre.import_specs.len());
            for (specifier, is_side_effect, is_dynamic, is_type_only) in pre.import_specs {
                let mut ctx = ReducerContext {
                    graph: &mut temp_graph,
                    facts: &empty_facts,
                    interner: &mut self.result.interner,
                    vfs,
                    root: &self.root,
                    diagnostics: &mut diagnostics,
                    topology: &self.topology,
                    file_set: Some(&self.file_set),
                    extension_index: Some(&self.extension_index),
                    config: Some(&self.config),
                    reducer_cache: &mut self.reducer_cache,
                };
                let resolution =
                    pipeline.resolve_specifier_for_file(&specifier, &from_file, &mut ctx);
                let (resolved_path, external_package) =
                    resolution_to_path_and_package(&resolution, &self.result.interner);
                imports.push(JsResolvedImport {
                    specifier,
                    resolved_path,
                    external_package,
                    kind: import_kind_str(is_side_effect, is_dynamic, is_type_only, &resolution)
                        .to_owned(),
                    is_type_only,
                });
            }
            entries.push(JsFileFactsEntry {
                status: "ok".to_string(),
                path: pre.rel_path,
                imports,
                exports: pre.exports,
                annotations: pre.annotations,
                diagnostics: vec![],
            });
        }

        entries
    }

    /// Stamps content with a `@soll-generated` header.
    ///
    /// Pure string manipulation — detects comment syntax from the file
    /// extension, then prepends or replaces the header block. No disk I/O
    /// or graph access.
    ///
    /// `sources` are root-relative paths for `@soll-source` lines.
    /// `hash` is the 16-char hex string for `@soll-hash`.
    /// `extension` is the bare file extension (e.g. `"js"`, `"py"`).
    ///
    /// Returns `Err` if the extension is not recognised by [`CommentSyntax`].
    pub fn stamp_generated_content(
        &self,
        content: &str,
        sources: &[&str],
        hash: &str,
        extension: &str,
    ) -> Result<String, String> {
        let syntax = CommentSyntax::for_extension(extension)
            .ok_or_else(|| format!("unsupported file extension: {extension}"))?;
        Ok(replace_or_prepend_header(
            content, sources, hash, None, &syntax,
        ))
    }

    /// Parses the `@soll-generated` header from a dist file on disk.
    ///
    /// `dist_path` is root-relative (e.g. `"dist/index.js"`). The file is
    /// read from disk at `self.root / dist_path`. Comment syntax is detected
    /// from the file extension. Returns `None` when:
    /// - the file does not exist
    /// - the extension is not recognised
    /// - the file has no complete `@soll-generated` header
    pub fn get_generated_header(&self, dist_path: &str) -> Option<ParsedHeaderData> {
        let abs_path = self.root.join(dist_path);
        let syntax = CommentSyntax::for_path(&abs_path)?;
        let content = std::fs::read_to_string(&abs_path).ok()?;
        let parsed = parse_header(&content, &syntax)?;
        Some(ParsedHeaderData {
            sources: parsed.sources,
            hash: parsed.hash,
        })
    }

    /// Adds a directed edge between two files, auto-creating nodes if needed.
    ///
    /// Both `from` and `to` may be absolute or root-relative paths. If a path
    /// is not yet in the graph, a new [`FileNode`] is created for it.
    pub fn add_edge(&mut self, from: &str, to: &str) {
        let from_id = self.resolve_or_create_node(from);
        let to_id = self.resolve_or_create_node(to);

        self.result.graph.add_edge(FileEdge {
            from: from_id,
            to: to_id,
            kind: Default::default(),
            is_type_only: false,
            symbol_flow: None,
        });
    }

    /// Removes all edges from `from` to `to`.
    ///
    /// Both paths may be absolute or root-relative. If either path is not
    /// in the graph, this is a no-op.
    pub fn remove_edge(&mut self, from: &str, to: &str) {
        let from_id = match self.resolve_file_id(from) {
            Some(id) => id,
            None => return,
        };
        let to_id = match self.resolve_file_id(to) {
            Some(id) => id,
            None => return,
        };

        self.result.graph.remove_edge(from_id, to_id);
    }

    /// Adds a file node to the graph with optional annotations and returns its [`FileId`].
    ///
    /// If the node already exists, its annotations are merged (new values overwrite).
    /// String annotations are serialized with [`TypeTag::String`] and a leading tag byte,
    /// matching the convention used by [`Annotations::set`].
    pub fn add_node_with_annotations(
        &mut self,
        path: &str,
        annotations: Option<&HashMap<String, String>>,
    ) -> FileId {
        let file_id = self.resolve_or_create_node(path);

        if let Some(ann_map) = annotations {
            if let Some(node) = self.result.graph.node_mut(file_id) {
                let raw_entries: Vec<Annotation> = ann_map
                    .iter()
                    .map(|(key, value)| {
                        let payload = postcard::to_allocvec(value)
                            .expect("postcard serialization must not fail");
                        let mut bytes = Vec::with_capacity(1 + payload.len());
                        bytes.push(TypeTag::String as u8);
                        bytes.extend_from_slice(&payload);
                        Annotation {
                            key: key.clone(),
                            value: bytes,
                        }
                    })
                    .collect();
                node.annotations.merge(Annotations::from_raw(raw_entries));
            }
        }

        file_id
    }

    /// Writes a plugin snapshot to the plugin store on disk.
    ///
    /// For the `"browser-test"` plugin, merges with any existing snapshot
    /// (updating edges by `(from, to)` key, keeping others). For all other
    /// plugins, writes a fresh snapshot that fully replaces the previous one.
    pub fn commit_plugin(
        &self,
        plugin_name: &str,
        snapshot: &PluginSnapshot,
    ) -> Result<(), String> {
        if plugin_name == "browser-test" {
            commit_browser_test_merged(&self.root, snapshot)
        } else {
            soll_store::plugin_store::write_snapshot(&self.root, plugin_name, snapshot)
                .map_err(|e| e.to_string())
        }
    }

    /// Resolves a path to an existing [`FileId`], or returns `None`.
    fn resolve_file_id(&self, path: &str) -> Option<FileId> {
        let ws = WorkspacePath::from_input(path, &self.root);
        self.result
            .interner
            .lookup(ws.as_rel_str())
            .map(FileId::new)
    }

    /// Resolves a path to a [`FileId`], creating the node if it does not exist.
    fn resolve_or_create_node(&mut self, path: &str) -> FileId {
        let rel_path = WorkspacePath::from_input(path, &self.root).into_rel();
        let file_id = FileId::from_root_relative(&rel_path, &mut self.result.interner);

        if self.result.graph.node(file_id).is_none() {
            self.result.graph.add_node(FileNode {
                file_id,
                path: rel_path,
                annotations: Annotations::new(),
            });
        }

        file_id
    }

    /// Computes the full input hash for a generated dist file.
    ///
    /// BFS-walks from the dist file's node plus the given source entrypoints
    /// through the graph's import edges, collecting content hashes and
    /// external dependency composite hashes. The result is a 16-character
    /// lowercase hex string compatible with the CLI's `soll config generated`
    /// hash.
    ///
    /// Returns `None` if the dist file is not in the graph.
    pub fn compute_generated_hash(&self, dist_path: &str, sources: &[String]) -> Option<String> {
        let graph = &self.result.graph;
        let interner = &self.result.interner;

        // Look up the dist file in the graph.
        let dist_intern_id = interner.lookup(dist_path)?;
        let dist_file_id = FileId::new(dist_intern_id);

        // BFS-walk transitive imports from the dist file + entrypoints.
        let mut visited: HashSet<FileId> = HashSet::new();
        let mut queue: VecDeque<FileId> = VecDeque::new();
        visited.insert(dist_file_id);
        queue.push_back(dist_file_id);

        // Seed entrypoints into the BFS.
        for ep in sources {
            if let Some(ep_intern_id) = interner.lookup(ep.as_str()) {
                let ep_file_id = FileId::new(ep_intern_id);
                if graph.node(ep_file_id).is_some() && visited.insert(ep_file_id) {
                    queue.push_back(ep_file_id);
                }
            }
        }

        while let Some(current) = queue.pop_front() {
            for edge in graph.imports(current) {
                if visited.insert(edge.to) {
                    queue.push_back(edge.to);
                }
            }
        }

        // Build content hash lookup from the result.
        let hash_lookup: HashMap<&str, [u8; 8]> = self
            .result
            .content_hashes
            .iter()
            .map(|(path, hash)| (path.as_str(), *hash))
            .collect();

        // Collect content hashes for all visited files except the dist file.
        let source_files: Vec<(&str, [u8; 8])> = visited
            .iter()
            .filter(|&&fid| fid != dist_file_id)
            .filter_map(|&fid| {
                let node = graph.node(fid)?;
                let path = node.path.as_str();
                let content_hash = hash_lookup.get(path)?;
                Some((path, *content_hash))
            })
            .collect();

        // Build file-to-externals index.
        let mut file_to_externals: HashMap<FileId, Vec<String>> = HashMap::new();
        for (pkg_name, file_ids) in graph.external_imported_by_iter() {
            for &file_id in file_ids {
                file_to_externals
                    .entry(file_id)
                    .or_default()
                    .push(pkg_name.to_string());
            }
        }

        // Load lockfile hashes.
        let lockfile_hashes = Self::load_lockfile_hashes(&self.root);

        // Collect external dep composite hashes.
        let mut seen_packages: HashSet<&str> = HashSet::new();
        let external_deps: Vec<(&str, [u8; 32])> = visited
            .iter()
            .filter(|&&fid| fid != dist_file_id)
            .flat_map(|fid| {
                file_to_externals
                    .get(fid)
                    .map(|v| v.as_slice())
                    .unwrap_or(&[])
            })
            .filter(|pkg_name| seen_packages.insert(pkg_name.as_str()))
            .filter_map(|pkg_name| {
                lockfile_hashes
                    .get(pkg_name.as_str())
                    .map(|h| (pkg_name.as_str(), h.0))
            })
            .collect();

        // Load the generated config from soll.toml so the config hash matches
        // what the CLI computes in `soll check generated --strict`.
        let config_hash = Self::load_generated_config(&self.root).content_hash();

        Some(compute_input_hash(
            &source_files,
            &external_deps,
            config_hash,
        ))
    }

    /// Probes the workspace root for known lockfile names and computes
    /// composite hashes for all packages found.
    ///
    /// Returns an empty map if no lockfile is found or parsing fails.
    /// Mirrors `load_lockfile_hashes_for_stamp` in the CLI.
    fn load_lockfile_hashes(root: &std::path::Path) -> HashMap<String, PackageCompositeHash> {
        const LOCKFILE_NAMES: &[&str] = &[
            "pnpm-lock.yaml",
            "package-lock.json",
            "yarn.lock",
            "bun.lock",
        ];

        for &name in LOCKFILE_NAMES {
            let lockfile_path = root.join(name);
            if !lockfile_path.is_file() {
                continue;
            }
            let content = match std::fs::read_to_string(&lockfile_path) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let parser = match parser_for_path(&lockfile_path) {
                Some(p) => p,
                None => continue,
            };
            let lockfile = match parser.parse(&content) {
                Ok(lf) => lf,
                Err(_) => continue,
            };
            return compute_composite_hashes(&lockfile);
        }
        HashMap::new()
    }

    /// Loads `GeneratedConfig` from soll.toml at the given root.
    ///
    /// Parses the `[plugins.generated]` table from the raw TOML. Returns an
    /// empty config (no files) when soll.toml does not exist or lacks the
    /// section. Mirrors `load_generated_config` in the CLI.
    fn load_generated_config(root: &std::path::Path) -> GeneratedConfig {
        let config_path = root.join("soll.toml");
        let content = match std::fs::read_to_string(&config_path) {
            Ok(c) => c,
            Err(_) => return GeneratedConfig { files: vec![] },
        };
        let table: toml::Value = match toml::from_str(&content) {
            Ok(t) => t,
            Err(_) => return GeneratedConfig { files: vec![] },
        };
        table
            .get("plugins")
            .and_then(|p| p.get("generated"))
            .and_then(|v| v.clone().try_into::<GeneratedConfig>().ok())
            .unwrap_or(GeneratedConfig { files: vec![] })
    }
}

/// Merges a browser-test plugin snapshot with any existing one on disk.
///
/// Reads the current snapshot (if any), builds a lookup by `(from, to)` edge key,
/// overlays new edges, and writes back. Nodes are fully replaced because the
/// caller provides a complete set of plugin nodes for this session.
fn commit_browser_test_merged(root: &Path, new_snapshot: &PluginSnapshot) -> Result<(), String> {
    let existing =
        soll_store::plugin_store::read_snapshot(root, "browser-test").map_err(|e| e.to_string())?;

    let merged = match existing {
        Some(mut old) => {
            // Merge edges: keyed by (from, to), new overwrites old.
            let mut edge_map: HashMap<(String, String), PluginEdge> = old
                .edges
                .drain(..)
                .map(|e| ((e.from.clone(), e.to.clone()), e))
                .collect();
            for edge in &new_snapshot.edges {
                edge_map.insert((edge.from.clone(), edge.to.clone()), edge.clone());
            }

            // Merge nodes: keyed by path, new overwrites old.
            let mut node_map: HashMap<String, PluginNode> =
                old.nodes.drain(..).map(|n| (n.path.clone(), n)).collect();
            for node in &new_snapshot.nodes {
                node_map.insert(node.path.clone(), node.clone());
            }

            PluginSnapshot {
                schema_version: PLUGIN_STORE_SCHEMA_VERSION,
                nodes: node_map.into_values().collect(),
                edges: edge_map.into_values().collect(),
            }
        }
        None => new_snapshot.clone(),
    };

    soll_store::plugin_store::write_snapshot(root, "browser-test", &merged)
        .map_err(|e| e.to_string())
}

/// Converts annotation entries from an [`Annotations`] bag into [`CachedAnnotation`] format.
///
/// Used when recording plugin nodes so that raw annotation bytes are persisted
/// in the same format as the fact cache.
#[cfg(not(test))]
fn annotations_to_cached(annotations: &Annotations) -> Vec<CachedAnnotation> {
    annotations
        .raw_entries()
        .iter()
        .map(|entry| CachedAnnotation {
            key: entry.key.clone(),
            value: entry.value.clone(),
        })
        .collect()
}

// ── napi-exported class (excluded from test builds) ──────────────────────────

/// JavaScript class wrapping the soll import graph engine.
///
/// Construct with `new Soll(options)` to build the graph, then
/// call query methods to compute affected sets.
///
/// Plugin-scoped mutations (via `addNode`, `addEdge` with `plugin` option)
/// are tracked in `plugin_mutations` and persisted to disk by `commit`.
#[cfg(not(test))]
#[napi_derive::napi]
pub struct Soll {
    inner: SollInner,
    /// Plugin-scoped graph mutations awaiting `commit`.
    ///
    /// Keyed by plugin name. Each value accumulates the nodes and edges
    /// added via `addNode` / `addEdge` with a `plugin` option until
    /// `commit(pluginName)` serializes them to the plugin store.
    plugin_mutations: HashMap<String, PluginSnapshot>,
}

#[cfg(not(test))]
#[napi_derive::napi]
impl Soll {
    /// Builds the import graph from the provided options.
    ///
    /// When `include` is empty, files are discovered automatically via git.
    /// When `enable` is provided, each provision name is enabled on the config
    /// before graph construction.
    #[napi(constructor)]
    pub fn new(options: crate::conversions::JsGraphOptions) -> napi::Result<Self> {
        let mut config = options
            .config
            .map(soll_core::config::SollConfig::from)
            .unwrap_or_default();

        // Apply enable list before graph build.
        if let Some(provisions) = &options.enable {
            for name in provisions {
                config
                    .enable_provision(name)
                    .map_err(napi::Error::from_reason)?;
            }
        }

        let input = BuildGraphInput {
            root: options.root,
            files: options.include,
            base_ref: None,
            config: Some(config),
        };
        let (inner, _initial_result) = SollInner::build(input, &OsFs);
        Ok(Self {
            inner,
            plugin_mutations: HashMap::new(),
        })
    }

    /// Returns the graph build statistics (file count, edge count, diagnostics).
    ///
    /// Returns live graph state — file and edge counts reflect mutations from
    /// `addNode`, `addEdge`, and `enable` calls, not just the initial build.
    #[napi(getter)]
    pub fn graph(&self) -> JsGraphResult {
        self.inner.get_graph_result()
    }

    /// Returns all files transitively affected by the given changed files.
    #[napi]
    pub fn get_affected_files(&self, changed_files: Vec<String>) -> JsAffectedResult {
        self.inner.get_affected_files(&changed_files)
    }

    /// Returns all file paths in the graph.
    #[napi]
    pub fn get_files(&self) -> Vec<String> {
        self.inner.get_files()
    }

    /// Returns all file paths identified as test entry points (bun).
    #[napi]
    pub fn get_test_files(&self) -> Vec<String> {
        self.inner.get_test_files()
    }

    /// Adds a file node to the graph with plugin-scoped tracking and optional annotations.
    ///
    /// The node is created (or updated) in the live graph and recorded in
    /// `plugin_mutations[options.plugin]` for later persistence via `commit`.
    #[napi]
    pub fn add_node(
        &mut self,
        path: String,
        options: crate::conversions::JsAddNodeOptions,
    ) -> napi::Result<()> {
        let file_id = self
            .inner
            .add_node_with_annotations(&path, options.annotations.as_ref());

        // Record the node in plugin mutations for later commit.
        let snapshot = self
            .plugin_mutations
            .entry(options.plugin)
            .or_insert_with(|| PluginSnapshot {
                schema_version: PLUGIN_STORE_SCHEMA_VERSION,
                nodes: Vec::new(),
                edges: Vec::new(),
            });

        let cached_annotations = self
            .inner
            .result
            .graph
            .node(file_id)
            .map(|n| annotations_to_cached(&n.annotations))
            .unwrap_or_default();

        let rel = WorkspacePath::from_input(&path, &self.inner.root)
            .into_rel()
            .as_str()
            .to_owned();
        snapshot.nodes.push(PluginNode {
            path: rel,
            annotations: cached_annotations,
        });

        Ok(())
    }

    /// Adds a directed edge between two files, auto-creating nodes if needed.
    ///
    /// When `options.plugin` is provided, the edge is also recorded in
    /// `plugin_mutations` for later persistence via `commit`.
    #[napi]
    pub fn add_edge(
        &mut self,
        from: String,
        to: String,
        options: Option<crate::conversions::JsAddEdgeOptions>,
    ) -> napi::Result<()> {
        self.inner.add_edge(&from, &to);

        // Track plugin-scoped edge if a plugin name is given.
        if let Some(opts) = options {
            if let Some(plugin) = opts.plugin {
                let snapshot =
                    self.plugin_mutations
                        .entry(plugin)
                        .or_insert_with(|| PluginSnapshot {
                            schema_version: PLUGIN_STORE_SCHEMA_VERSION,
                            nodes: Vec::new(),
                            edges: Vec::new(),
                        });
                let from_rel = WorkspacePath::from_input(&from, &self.inner.root)
                    .into_rel()
                    .as_str()
                    .to_owned();
                let to_rel = WorkspacePath::from_input(&to, &self.inner.root)
                    .into_rel()
                    .as_str()
                    .to_owned();
                snapshot.edges.push(PluginEdge {
                    from: from_rel,
                    to: to_rel,
                });
            }
        }

        Ok(())
    }

    /// Removes all edges from `from` to `to`.
    ///
    /// Returns `this` for fluent chaining.
    #[napi]
    pub fn remove_edge(&mut self, from: String, to: String) -> napi::Result<()> {
        self.inner.remove_edge(&from, &to);
        Ok(())
    }

    /// Persists plugin-scoped mutations to the plugin store on disk.
    ///
    /// For `"browser-test"`, merges with any existing snapshot (updating edges
    /// by `(from, to)` key, keeping others). For all other plugins, writes a
    /// fresh snapshot that fully replaces the previous one. After commit, the
    /// plugin's in-memory mutations are cleared.
    #[napi]
    pub fn commit(&mut self, plugin_name: String) -> napi::Result<()> {
        let snapshot = self
            .plugin_mutations
            .remove(&plugin_name)
            .unwrap_or_else(|| PluginSnapshot {
                schema_version: PLUGIN_STORE_SCHEMA_VERSION,
                nodes: Vec::new(),
                edges: Vec::new(),
            });

        self.inner
            .commit_plugin(&plugin_name, &snapshot)
            .map_err(napi::Error::from_reason)
    }

    /// Rebuilds the graph after file changes.
    ///
    /// Invalidates the given files in the facts cache and rebuilds the graph.
    /// Updates file_set and extension_index for added/removed files.
    /// Reuses cached discovery, topology, and config.
    /// Returns updated graph stats.
    #[napi]
    pub fn rebuild(&mut self, changed_files: Vec<String>) -> napi::Result<JsGraphResult> {
        let paths: Vec<PathBuf> = changed_files.iter().map(PathBuf::from).collect();
        let _result = self.inner.rebuild(paths, &OsFs);
        Ok(self.inner.get_graph_result())
    }

    /// Return resolved import/export facts for each path in `paths`.
    ///
    /// `paths` may be absolute or root-relative. The result array is parallel
    /// to `paths`: index N of the result corresponds to index N of `paths`.
    ///
    /// Each file is freshly parsed and resolved on every call. Files that do
    /// not exist on disk return `{ status: "not_found" }` rather than causing
    /// an error. The graph is never mutated.
    ///
    /// **Limitation:** the pipeline runs only the built-in reducers composed
    /// from `SollConfig`. Plugin-contributed reducers (Kotlin, PHP, Rust, GHA,
    /// framework aliases) are not active, so non-TS/TSX files will under-resolve.
    /// Use `getAffectedFiles` if you need full-fidelity resolution for those
    /// languages.
    #[napi]
    pub fn get_file_facts(&mut self, paths: Vec<String>) -> napi::Result<Vec<JsFileFactsEntry>> {
        Ok(self.inner.get_file_facts(&paths, &OsFs))
    }

    /// Return resolved import/export facts for *every* file in the graph.
    ///
    /// Optional `extras` is a list of file paths (absolute or root-relative)
    /// to force-include. Each is checked for existence on disk; missing
    /// files are silently dropped, files already in the graph are no-ops,
    /// and new files trigger an internal rebuild that mutates the graph
    /// (subsequent `getAffectedFiles` calls also see them).
    ///
    /// Always returns the full graph; callers wanting a single file should
    /// filter the result on the JS side. Each entry has `status: "ok"` —
    /// missing extras drop out before the walk so `not_found` is unused.
    ///
    /// Per-entry `diagnostics` is empty here; the build's aggregate
    /// diagnostics live on `soll.graph.diagnostics`. This is the main
    /// behaviour difference from `getFileFacts`.
    ///
    /// **Limitation:** same `PluginReducers::empty()` constraint as
    /// `getFileFacts` — plugin-contributed reducers are not active.
    #[napi]
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
    ) -> napi::Result<Vec<JsFileFactsEntry>> {
        Ok(self.inner.get_graph(extras, &OsFs))
    }

    /// Parses the `@soll-generated` header from a dist file on disk.
    ///
    /// `dist_path` is root-relative. Returns `null` when no complete
    /// header is found, the file doesn't exist, or the extension is
    /// not recognised.
    #[napi]
    pub fn get_generated_header(
        &self,
        dist_path: String,
    ) -> Option<crate::conversions::JsParsedHeader> {
        self.inner
            .get_generated_header(&dist_path)
            .map(|h| crate::conversions::JsParsedHeader {
                sources: h.sources,
                hash: h.hash,
            })
    }

    /// Computes the full input hash for a generated dist file.
    ///
    /// Uses the instance's graph to BFS-walk transitive imports from
    /// the given source entrypoints. Returns a 16-char hex string.
    /// Throws if the dist file is not in the graph.
    #[napi]
    pub fn compute_generated_hash(
        &self,
        dist_path: String,
        sources: Vec<String>,
    ) -> napi::Result<String> {
        self.inner
            .compute_generated_hash(&dist_path, &sources)
            .ok_or_else(|| {
                napi::Error::from_reason(format!("dist file '{}' not found in graph", dist_path))
            })
    }

    /// Stamps content with a `@soll-generated` header.
    ///
    /// Pure string manipulation — no disk I/O. `extension` is the bare
    /// file extension (e.g. `"js"`). Throws if the extension is not
    /// recognised.
    #[napi]
    pub fn stamp_generated_content(
        &self,
        content: String,
        sources: Vec<String>,
        hash: String,
        extension: String,
    ) -> napi::Result<String> {
        let source_refs: Vec<&str> = sources.iter().map(String::as_str).collect();
        self.inner
            .stamp_generated_content(&content, &source_refs, &hash, &extension)
            .map_err(napi::Error::from_reason)
    }

    /// Enables browser test selection for a named integration.
    ///
    /// Loads the plugin snapshot for the integration (written by the bundler
    /// plugin and the Playwright fixture), adding all recorded nodes and edges
    /// to the graph so that `getAffectedFiles` naturally traverses
    /// test→chunk→source chains. After this call, affected-set queries include
    /// test files that loaded affected chunks.
    ///
    /// This is the primary API for integrations — they call `enable("playwright")`
    /// and then use `getAffectedFiles` without dealing with overlays or edges.
    #[napi]
    pub fn enable(&mut self, name: String) -> napi::Result<()> {
        // Load the plugin snapshot for this integration and add all its nodes
        // and edges to the live graph.
        let snapshot = soll_store::plugin_store::read_snapshot(&self.inner.root, &name)
            .map_err(|e| napi::Error::from_reason(e.to_string()))?;

        if let Some(snapshot) = snapshot {
            for node in &snapshot.nodes {
                self.inner.add_node_with_annotations(&node.path, None);
            }
            for edge in &snapshot.edges {
                self.inner.add_edge(&edge.from, &edge.to);
            }
        }

        Ok(())
    }
}

// ── Standalone napi-exported functions ────────────────────────────────────────

/// Returns the git repository root for a directory.
///
/// Walks up from `dir` to find the `.git` directory, then returns the
/// canonicalized working directory path. Throws if `dir` is not inside
/// a git repository.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_git_root(dir: Option<String>) -> napi::Result<String> {
    let start = match dir {
        Some(d) => std::path::PathBuf::from(d),
        None => std::env::current_dir()
            .map_err(|e| napi::Error::from_reason(format!("failed to get cwd: {e}")))?,
    };
    let root = GitSourceDiscovery::find_git_root(&start)
        .map_err(|e| napi::Error::from_reason(e.to_string()))?;
    Ok(root.to_string_lossy().to_string())
}

/// Returns all files changed since the merge-base with the default branch.
///
/// Combines committed changes (since merge-base with main/master), uncommitted
/// changes (staged + unstaged), and untracked files. Returns absolute paths.
///
/// When `base_branch` is `None`, auto-detects the default branch (main or master).
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_changed_files(root: String, base_branch: Option<String>) -> napi::Result<Vec<String>> {
    let files = GitSourceDiscovery::compute_all_changes(
        std::path::Path::new(&root),
        base_branch.as_deref(),
    )
    .map_err(|e| napi::Error::from_reason(e.to_string()))?;
    Ok(files
        .into_iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect())
}
