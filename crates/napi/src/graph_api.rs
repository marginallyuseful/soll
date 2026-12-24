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
use soll_core::path::{normalize_path, RootRelativePath};
#[cfg(not(test))]
use soll_core::vfs::OsFs;
use soll_core::vfs::Vfs;
use soll_core::workspace::WorkspaceTopology;
use soll_core::FileId;
use soll_core::{Diagnostic, ErrorCode};
use soll_discovery::GitSourceDiscovery;
use soll_discovery::SourceSnapshot;
use soll_graph::cached_builder::{unknown_deleted_paths, RestoredPath};
use soll_graph::directory_dependents::DirectoryDependents;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::types::{FileEdge, FileNode};
use soll_graph::SelectionTask;
use soll_lockfile::composite::compute_composite_hashes;
use soll_lockfile::parser::parser_for_path;
use soll_lockfile::types::PackageCompositeHash;
use soll_plugin::builtins::generated::comment_syntax::CommentSyntax;
use soll_plugin::builtins::generated::config::GeneratedConfig;
use soll_plugin::builtins::generated::header::{parse_header, replace_or_prepend_header};
use soll_plugin::builtins::generated::input_hash::compute_input_hash;
use soll_resolver::extension_probing::{build_extension_index, ExtensionIndex};
use soll_store::git_cache::GitCache;
use soll_store::plugin_store::{merge_snapshots, PluginSnapshot};
#[cfg(not(test))]
use soll_store::plugin_store::{PluginEdge, PluginNode, PLUGIN_STORE_SCHEMA_VERSION};
use soll_store::traits::BlobCache;
#[cfg(not(test))]
use soll_store::types::CachedAnnotation;

use crate::conversions::{
    diagnostics_to_js, JsAffectedFile, JsAffectedResult, JsAnnotation, JsBazelChange, JsDiagnostic,
    JsGraphResult,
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
    /// Edge and node changes that callers made to the live graph, in order.
    ///
    /// A graph that a query builds for restored paths replays them.
    mutations: Vec<GraphMutation>,
}

#[derive(Debug, Clone)]
enum GraphMutation {
    AddNode {
        path: String,
        annotations: Option<HashMap<String, String>>,
    },
    AddEdge {
        from: String,
        to: String,
    },
    RemoveEdge {
        from: String,
        to: String,
    },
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
    ///
    /// Returns `Err` with the parse message when `input.config` is `None` and
    /// `soll.toml` under the root does not parse.
    pub fn build(input: BuildGraphInput, vfs: &dyn Vfs) -> Result<(Self, JsGraphResult), String> {
        let root = PathBuf::from(&input.root);

        // Use provided config, or fall back to loading from soll.toml / default.
        let config = match input.config {
            Some(config) => config,
            None => {
                let (config, warnings) = SollConfig::load_or_default(&root, vfs)?;
                for warning in warnings {
                    eprintln!("{warning}");
                }
                config
            }
        };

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
            mutations: Vec::new(),
        };
        Ok((inner, js_result))
    }

    /// Returns the files that a change affects, selected for running tests.
    ///
    /// Selects with [`SelectionTask::Test`]. The caller does not choose the task.
    pub fn get_affected_test_files(&self, changed_files: &[String]) -> JsAffectedResult {
        self.get_affected_files(changed_files, SelectionTask::Test)
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Changed file paths may be absolute or root-relative. Absolute paths
    /// are converted to root-relative before looking up in the interner,
    /// because FileIds are interned with root-relative keys.
    pub fn get_affected_files(
        &self,
        changed_files: &[String],
        task: SelectionTask,
    ) -> JsAffectedResult {
        let missing = unknown_deleted_paths(&self.root, changed_files, |path| {
            self.result.interner.lookup(path).is_some()
        });
        let restored_build = (!missing.is_empty())
            .then(|| self.restored_build(&missing))
            .flatten()
            .map(|mut cached| {
                self.replay_mutations(&mut cached.result);
                cached
            });
        let (result, restored) = match &restored_build {
            Some(cached) => (&cached.result, cached.restored.as_slice()),
            None => (&self.result, &[][..]),
        };
        let (affected, restored_ids, unresolved) =
            self.affected_in(result, restored, changed_files, task);
        let select_all = unresolved || (!missing.is_empty() && restored_build.is_none());
        let mut diagnostics = diagnostics_to_js(&result.diagnostics);
        if select_all {
            diagnostics.extend(missing.iter().map(|path| JsDiagnostic {
                code: "CHANGED_FILE_NOT_IN_GRAPH".to_owned(),
                message: format!(
                    "changed path {path} has no file, no content at the revision and no importer: every file is selected"
                ),
                file: Some(path.clone()),
                help: None,
            }));
        }

        let ids: Vec<soll_core::FileId> = if select_all {
            result.graph.nodes_by_path().map(|n| n.file_id).collect()
        } else {
            affected.all_files().iter().copied().collect()
        };
        let affected_files: Vec<JsAffectedFile> = ids
            .into_iter()
            .filter(|id| !restored_ids.contains(id))
            .filter_map(|id| result.graph.node(id))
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

        let changed: Vec<PathBuf> = changed_files.iter().map(PathBuf::from).collect();
        let bazel_changes = soll_lockfile::manifest::bazel_changes_in(&self.root, &changed)
            .iter()
            .map(JsBazelChange::from)
            .collect();

        JsAffectedResult {
            affected_files,
            bazel_changes,
            diagnostics,
        }
    }

    fn restored_build(
        &self,
        missing: &[String],
    ) -> Option<soll_graph::cached_builder::CachedBuildResult> {
        let mut builder =
            soll_graph::cached_builder::CachedGraphBuilder::new(&self.root, self.config.clone())
                .with_manifest_write(false)
                .with_restore_candidates(missing.to_vec(), None);
        let live_files: Vec<PathBuf> = self
            .file_set
            .iter()
            .map(|relative| self.root.join(relative))
            .collect();
        builder = builder.with_files(live_files);
        builder
            .build(&soll_core::vfs::OsFs, &mut ReducerCache::new())
            .ok()
    }

    fn replay_mutations(&self, result: &mut GraphBuildResult) {
        for mutation in &self.mutations {
            match mutation {
                GraphMutation::AddNode { path, annotations } => {
                    insert_node(result, &self.root, path, annotations.as_ref());
                }
                GraphMutation::AddEdge { from, to } => insert_edge(result, &self.root, from, to),
                GraphMutation::RemoveEdge { from, to } => {
                    delete_edge(result, &self.root, from, to);
                }
            }
        }
    }

    fn affected_in(
        &self,
        result: &GraphBuildResult,
        restored: &[RestoredPath],
        changed_files: &[String],
        task: SelectionTask,
    ) -> (
        soll_graph::affected::AffectedSet,
        HashSet<soll_core::FileId>,
        bool,
    ) {
        let changed_ids: Vec<soll_core::FileId> = changed_files
            .iter()
            .filter_map(|path| {
                let lookup_key = to_root_relative(path, &self.root);
                result
                    .interner
                    .lookup(lookup_key.as_str())
                    .map(soll_core::FileId::new)
            })
            .collect();
        let restored_ids: HashSet<soll_core::FileId> = restored
            .iter()
            .filter_map(|restored| result.interner.lookup(&restored.path))
            .map(soll_core::FileId::new)
            .collect();
        let directory_dependents = DirectoryDependents::of(&result.graph);
        let unresolved = restored.iter().any(|restored| {
            !restored.in_revision
                && result
                    .interner
                    .lookup(&restored.path)
                    .map(soll_core::FileId::new)
                    .is_none_or(|id| result.graph.imported_by(id).next().is_none())
                && !directory_dependents.covers(&restored.path)
        });

        let (changed_packages, deopts) = self.resolve_manifest_changes(changed_files);
        let mut affected = if restored_ids.is_empty() {
            soll_graph::affected::AffectedSet::compute_with_deps(
                &changed_ids,
                &changed_packages,
                &result.graph,
                task,
            )
        } else {
            soll_graph::affected::AffectedSet::compute_with_deps_overlaid(
                &changed_ids,
                &changed_packages,
                &restored_ids,
                &result.graph,
                task,
            )
        };
        let changed_relative: Vec<String> = changed_files
            .iter()
            .map(|path| to_root_relative(path, &self.root))
            .collect();
        directory_dependents.add_readers_of_changed(
            &mut affected,
            &result.graph,
            &result.interner,
            &changed_relative,
            task,
        );
        affected.apply_deopts_with_packages(
            &result.graph,
            &deopts,
            &|dir| soll_lockfile::manifest::is_bazel_package_dir(&self.root, dir),
            task,
        );
        (affected, restored_ids, unresolved)
    }

    /// Runs `getAffectedFiles` for the napi wrapper.
    ///
    /// `second_argument` is the JS type of the second argument of the call.
    /// The method takes `changedFiles` only. Any second argument that is not
    /// `undefined` is an error that names `getAffectedTestFiles`.
    pub fn call_get_affected_files(
        &self,
        changed_files: &[String],
        second_argument: napi::ValueType,
    ) -> napi::Result<JsAffectedResult> {
        if second_argument != napi::ValueType::Undefined {
            return Err(napi::Error::from_reason(
                "getAffectedFiles takes changedFiles only and no options. \
                 Use getAffectedTestFiles(changedFiles) to select tests."
                    .to_string(),
            ));
        }
        Ok(self.get_affected_files(changed_files, SelectionTask::default()))
    }

    /// Resolves changed external packages and conservative-deopt records by
    /// auto-detecting dependency-manifest changes among `changed_files` (F-1).
    ///
    /// Gated by `self.config.affected.manifest_deopt` -- the same config
    /// toggle the CLI honours, so there is a single enable/disable
    /// mechanism across both entry points. When a manifest is found among
    /// `changed_files`, its base pre-image is read at the merge-base with
    /// the repo's default branch (matching the semantics `get_changed_files`
    /// already uses to compute the changed-file set in the first place),
    /// via [`GitSourceDiscovery::read_file_at_rev`] -- an in-process git
    /// object database read, not a `git` subprocess, since this runs on the
    /// `getAffectedFiles` hot path. When running on the default branch itself
    /// the merge-base is HEAD, so a committed bump would read identical
    /// content at base and on disk; a degenerate-base fallback then re-reads
    /// at the merge-base's first parent (`{base}~1`) to recover the real
    /// pre-image. Deopt-scope resolution is shared with the CLI/jni paths via
    /// [`AffectedSet::apply_deopts`], but this base selection is napi/jni-specific.
    fn resolve_manifest_changes(
        &self,
        changed_files: &[String],
    ) -> (HashSet<String>, Vec<soll_lockfile::manifest::Deopt>) {
        if !self.config.affected.manifest_deopt {
            return (HashSet::new(), Vec::new());
        }

        let manifest_paths: Vec<PathBuf> = changed_files
            .iter()
            .map(|p| PathBuf::from(to_root_relative(p, &self.root)))
            .filter(|p| soll_lockfile::manifest::classify(p).is_some())
            .collect();

        if manifest_paths.is_empty() {
            return (HashSet::new(), Vec::new());
        }

        let merge_base = GitSourceDiscovery::detect_default_branch(&self.root)
            .ok()
            .and_then(|branch| GitSourceDiscovery::compute_merge_base(&self.root, &branch).ok());

        let read_base = |p: &Path| {
            let rel = p.to_string_lossy().to_string();
            let base = merge_base.as_deref()?;
            let candidate = GitSourceDiscovery::read_file_at_rev(&self.root, base, &rel);
            // Degenerate-base fallback (mirrors the CLI's HEAD~1 recovery): running on
            // the default branch itself makes the merge-base == HEAD, so a committed
            // manifest bump reads identical content at base and on disk — a false
            // "nothing changed". Fall back to the merge-base's first parent, the real
            // pre-image for the just-merged change. Only fires when base == disk, which
            // for a manifest the caller reported as changed is precisely the on-default-
            // branch case.
            if let Some(ref current) = candidate {
                if std::fs::read_to_string(self.root.join(p)).ok().as_ref() == Some(current) {
                    if let Some(parent) =
                        GitSourceDiscovery::read_file_at_rev(&self.root, &format!("{base}~1"), &rel)
                    {
                        return Some(parent);
                    }
                }
            }
            candidate
        };
        let read_current = |p: &Path| std::fs::read_to_string(self.root.join(p)).ok();

        let resolution = soll_lockfile::manifest::resolve_manifest_changes(
            &manifest_paths,
            &read_base,
            &read_current,
        );
        (resolution.changed_packages, resolution.deopts)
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
        // Changed files may be absolute or root-relative — normalize to
        // root-relative for file_set operations, use original for VFS checks.
        for path in &changed_files {
            let rel_key = if path.is_absolute() || path.starts_with(&self.root) {
                // Convert absolute path to root-relative
                RootRelativePath::from_absolute(&normalize_path(path), &self.root)
                    .map(|r| r.as_str().to_owned())
                    .unwrap_or_else(|| path.to_string_lossy().to_string())
            } else {
                path.to_string_lossy().to_string()
            };

            // Check existence using the path as given (may be absolute or
            // VFS-compatible relative)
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
            .nodes_by_path()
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
        #[allow(clippy::disallowed_methods)]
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
            .nodes_by_path()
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
        insert_edge(&mut self.result, &self.root, from, to);
        self.mutations.push(GraphMutation::AddEdge {
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }

    /// Removes all edges from `from` to `to`.
    ///
    /// Both paths may be absolute or root-relative. If either path is not
    /// in the graph, this is a no-op.
    pub fn remove_edge(&mut self, from: &str, to: &str) {
        delete_edge(&mut self.result, &self.root, from, to);
        self.mutations.push(GraphMutation::RemoveEdge {
            from: from.to_owned(),
            to: to.to_owned(),
        });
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
        self.mutations.push(GraphMutation::AddNode {
            path: path.to_owned(),
            annotations: annotations.cloned(),
        });
        insert_node(&mut self.result, &self.root, path, annotations)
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

    /// Mutable access to the inner build result. Intended for tests that
    /// need to simulate post-build mutations (e.g. attaching annotations
    /// or adding synthetic edges); not part of the supported napi surface.
    #[doc(hidden)]
    pub fn result_mut_unstable(&mut self) -> &mut soll_graph::facts_pipeline::GraphBuildResult {
        &mut self.result
    }

    /// Returns the full import graph as a sorted vector of per-file payloads.
    ///
    /// `extras` is an optional list of file paths (absolute or root-relative)
    /// to force-include. Each is checked on disk:
    /// - missing files are silently dropped;
    /// - files already in the graph are no-ops;
    /// - absolute paths that lie outside the workspace root are dropped and
    ///   produce an `IoError` diagnostic on `self.result.diagnostics`;
    /// - new files trigger an internal rebuild that mutates the live graph.
    ///
    /// Per-entry payloads carry decoded annotations, exports, file→file edges
    /// (with `rawSpecifier`, `kind`, `isTypeOnly`, `symbols`), and
    /// file→external-package edges. See `crate::get_graph` for the walker.
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
        vfs: &dyn Vfs,
    ) -> Vec<crate::conversions::JsFileEntry> {
        // Step 0: warm-cache builds — re-populate parsed_files if a graph-cache
        // hit left it empty. The per-file blob cache keeps this cheap on
        // unchanged files.
        if self.result.parsed_files.is_empty() && !self.file_set.is_empty() {
            let _ = self.rebuild(Vec::new(), vfs);
        }

        // Step 1: handle extras. Filter to existing-on-disk paths that are
        // not already in the graph, then trigger one rebuild for them.
        // Inputs may be absolute, prefixed with the root, or already
        // root-relative — match `rebuild`'s normalisation rules.
        if let Some(extras) = extras {
            let mut new_paths: Vec<PathBuf> = Vec::new();
            for p in &extras {
                let path = std::path::Path::new(p);
                let rel = if path.is_absolute() || path.starts_with(&self.root) {
                    match RootRelativePath::from_absolute(&normalize_path(path), &self.root) {
                        Some(r) => r.as_str().to_owned(),
                        None => {
                            // Absolute path outside the workspace root: feeding
                            // the raw string into `rebuild` would let `Path::join`
                            // discard the root and pollute the live graph with a
                            // non-root-relative key. Surface a diagnostic instead.
                            self.result.diagnostics.push(
                                Diagnostic::new(
                                    ErrorCode::IoError,
                                    format!("extras path {p:?} is outside workspace root"),
                                )
                                .with_file(p.clone()),
                            );
                            continue;
                        }
                    }
                } else {
                    p.to_owned()
                };
                if self.file_set.contains(rel.as_str()) {
                    continue;
                }
                let abs = self.root.join(&rel);
                if !vfs.is_file(&abs) {
                    continue;
                }
                new_paths.push(abs);
            }
            if !new_paths.is_empty() {
                let _ = self.rebuild(new_paths, vfs);
            }
        }

        crate::get_graph::build_entries(&self.result)
    }
}

fn create_node(result: &mut GraphBuildResult, root: &Path, path: &str) -> FileId {
    let rel = to_root_relative(path, root);
    let rel_path = RootRelativePath::new(rel);
    let file_id = FileId::from_root_relative(&rel_path, &mut result.interner);

    if result.graph.node(file_id).is_none() {
        result.graph.add_node(FileNode {
            file_id,
            path: rel_path,
            annotations: Annotations::new(),
        });
    }

    file_id
}

fn insert_node(
    result: &mut GraphBuildResult,
    root: &Path,
    path: &str,
    annotations: Option<&HashMap<String, String>>,
) -> FileId {
    let file_id = create_node(result, root, path);

    if let Some(ann_map) = annotations {
        if let Some(node) = result.graph.node_mut(file_id) {
            let raw_entries: Vec<Annotation> = ann_map
                .iter()
                .map(|(key, value)| {
                    let payload =
                        postcard::to_allocvec(value).expect("postcard serialization must not fail");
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

fn insert_edge(result: &mut GraphBuildResult, root: &Path, from: &str, to: &str) {
    let from_id = create_node(result, root, from);
    let to_id = create_node(result, root, to);

    result.graph.add_edge(FileEdge {
        from: from_id,
        to: to_id,
        kind: Default::default(),
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
}

fn delete_edge(result: &mut GraphBuildResult, root: &Path, from: &str, to: &str) {
    let lookup = |path: &str| {
        let rel = to_root_relative(path, root);
        result.interner.lookup(rel.as_str()).map(FileId::new)
    };
    if let (Some(from_id), Some(to_id)) = (lookup(from), lookup(to)) {
        result.graph.remove_edge(from_id, to_id);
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

    let merged = merge_snapshots(existing, new_snapshot);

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

/// Converts a changed-file path to a root-relative string for interner lookup.
///
/// If the path is absolute, it is stripped of the root prefix and normalised
/// to forward slashes via [`soll_core::path::RootRelativePath::from_absolute`].
/// If the path is already relative, it is returned as-is (assumed root-relative).
fn to_root_relative(path: &str, root: &std::path::Path) -> String {
    let p = std::path::Path::new(path);
    if p.is_absolute() {
        soll_core::path::RootRelativePath::from_absolute(p, root)
            .map(|r| r.as_str().to_owned())
            .unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    }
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
                let warnings = config
                    .enable_provision(name)
                    .map_err(napi::Error::from_reason)?;
                for warning in warnings {
                    eprintln!("{warning}");
                }
            }
        }

        let input = BuildGraphInput {
            root: options.root,
            files: options.include,
            base_ref: None,
            config: Some(config),
        };
        let (inner, _initial_result) =
            SollInner::build(input, &OsFs).map_err(napi::Error::from_reason)?;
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

    /// Returns the files that a change affects, selected for running tests.
    ///
    /// Takes no task. Selection uses `SelectionTask::Test`, so a barrel keeps
    /// the tests that load it.
    #[napi]
    pub fn get_affected_test_files(&self, changed_files: Vec<String>) -> JsAffectedResult {
        self.inner.get_affected_test_files(&changed_files)
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Takes `changedFiles` only. Selection follows every edge, as
    /// `SelectionTask::default()` does. A second argument that is not
    /// `undefined` throws an error that names `getAffectedTestFiles`.
    #[napi]
    pub fn get_affected_files(
        &self,
        changed_files: Vec<String>,
        options: napi::JsUnknown,
    ) -> napi::Result<JsAffectedResult> {
        self.inner
            .call_get_affected_files(&changed_files, options.get_type()?)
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

        let rel = to_root_relative(&path, &self.inner.root);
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
                let from_rel = to_root_relative(&from, &self.inner.root);
                let to_rel = to_root_relative(&to, &self.inner.root);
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

    /// Returns the full import graph as an array of per-file entries.
    ///
    /// `extras` is an optional list of file paths (absolute or
    /// root-relative) to force-include. Each is checked on disk; missing
    /// files are silently dropped, files already in the graph are no-ops,
    /// and new files trigger an internal rebuild that mutates the live
    /// graph (subsequent `getAffectedFiles` / `getGraph` calls see them).
    ///
    /// Per-entry payload: `path`, decoded `annotations`, `exports`, file→file
    /// `imports` (with `rawSpecifier`, `kind`, `isTypeOnly`, `symbols`),
    /// and file→external-package `externalImports`.
    #[napi]
    pub fn get_graph(
        &mut self,
        extras: Option<Vec<String>>,
    ) -> napi::Result<Vec<crate::conversions::JsFileEntry>> {
        Ok(self.inner.get_graph(extras, &OsFs))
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
