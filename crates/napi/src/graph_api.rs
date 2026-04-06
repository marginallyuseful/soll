//! napi-exported class for graph construction and querying.
//!
//! Exposes a `FileScope` class that holds the built import graph and
//! provides methods for querying affected files.
//! Each instance is self-contained with no module-level state.
//!
//! The inner pure-Rust struct [`FileScopeInner`] is also accessible
//! for unit testing without the napi runtime. The `#[napi]` wrapper
//! is excluded from test builds (`#[cfg(not(test))]`).

use std::path::PathBuf;

use filescope_core::annotations::Annotations;
use filescope_core::config::FilescopeConfig;
use filescope_core::path::RootRelativePath;
#[cfg(not(test))]
use filescope_core::vfs::OsFs;
use filescope_core::vfs::Vfs;
use filescope_core::FileId;
use filescope_discovery::{DiscoveryOptions, GitSourceDiscovery, SourceDiscovery};
use filescope_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use filescope_graph::types::{FileEdge, FileNode};
use filescope_resolver::composite_discovery::discover_topology_with_files;

use crate::conversions::{diagnostics_to_js, JsAffectedFile, JsAffectedResult, JsGraphResult};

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
    /// active. When `None`, [`FilescopeConfig::load_or_default`] is used
    /// to auto-load from `filescope.toml` at the workspace root.
    pub config: Option<FilescopeConfig>,
}

/// Instance-based graph state holding the build result and workspace root.
///
/// Created by [`FileScopeInner::build`], then queried via the
/// `get_affected_*` methods. No module-level state is involved.
pub struct FileScopeInner {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root used for this build.
    root: PathBuf,
}

impl FileScopeInner {
    /// Builds the import graph and returns a new instance holding the result.
    ///
    /// When `input.files` is non-empty, those files are used directly.
    /// When empty, files are discovered automatically via git.
    /// The `vfs` parameter controls filesystem access for the graph
    /// pipeline (discovery always uses the real filesystem).
    pub fn build(input: BuildGraphInput, vfs: &dyn Vfs) -> (Self, JsGraphResult) {
        let root = PathBuf::from(&input.root);

        let files: Vec<PathBuf> = if input.files.is_empty() {
            let options = DiscoveryOptions {
                base_ref: input.base_ref.clone(),
                ..Default::default()
            };
            match GitSourceDiscovery::new().discover(&root, &options) {
                Ok(snapshot) => snapshot.all_files,
                Err(_) => vec![],
            }
        } else {
            input.files.iter().map(PathBuf::from).collect()
        };

        let topology = discover_topology_with_files(&root, vfs, Some(&files));

        // Use provided config, or fall back to loading from filescope.toml / default.
        let config = input
            .config
            .unwrap_or_else(|| FilescopeConfig::load_or_default(&root, vfs));

        let input = PipelineInput {
            files: &files,
            root: &root,
            topology: &topology,
            vfs,
            file_set: None,
            extension_index: None,
            git_unchanged: None,
        };
        let (result, _timing) = FactsPipelineBuilder::new()
            .with_config(config)
            .build(&input);

        let file_count = result.graph.node_count() as u32;
        let edge_count = result.graph.edge_count() as u32;
        let diagnostics = diagnostics_to_js(&result.diagnostics);

        let js_result = JsGraphResult {
            file_count,
            edge_count,
            diagnostics,
        };

        let inner = Self { result, root };
        (inner, js_result)
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Changed file paths may be absolute or root-relative. Absolute paths
    /// are converted to root-relative before looking up in the interner,
    /// because FileIds are interned with root-relative keys.
    pub fn get_affected_files(&self, changed_files: &[String]) -> JsAffectedResult {
        let changed_ids: Vec<filescope_core::FileId> = changed_files
            .iter()
            .filter_map(|path| {
                let lookup_key = to_root_relative(path, &self.root);
                self.result
                    .interner
                    .lookup(lookup_key.as_str())
                    .map(filescope_core::FileId::new)
            })
            .collect();

        let affected =
            filescope_graph::affected::AffectedSet::compute(&changed_ids, &self.result.graph);

        let affected_files: Vec<JsAffectedFile> = affected
            .all_files()
            .iter()
            .filter_map(|&id| self.result.graph.node(id))
            .map(|node| JsAffectedFile {
                path: node.path.as_str().to_owned(),
            })
            .collect();

        JsAffectedResult {
            affected_files,
            diagnostics: diagnostics_to_js(&self.result.diagnostics),
        }
    }

    /// Returns all file paths in the graph.
    pub fn get_files(&self) -> Vec<String> {
        self.result
            .graph
            .nodes()
            .map(|n| n.path.as_str().to_owned())
            .collect()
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
            annotations: Annotations::new(),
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

    /// Resolves a path to an existing [`FileId`], or returns `None`.
    fn resolve_file_id(&self, path: &str) -> Option<FileId> {
        let rel = to_root_relative(path, &self.root);
        self.result.interner.lookup(rel.as_str()).map(FileId::new)
    }

    /// Resolves a path to a [`FileId`], creating the node if it does not exist.
    fn resolve_or_create_node(&mut self, path: &str) -> FileId {
        let rel = to_root_relative(path, &self.root);
        let rel_path = RootRelativePath::new(rel);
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
}

/// Converts a changed-file path to a root-relative string for interner lookup.
///
/// If the path is absolute, it is stripped of the root prefix and normalised
/// to forward slashes via [`filescope_core::path::RootRelativePath::from_absolute`].
/// If the path is already relative, it is returned as-is (assumed root-relative).
fn to_root_relative(path: &str, root: &std::path::Path) -> String {
    let p = std::path::Path::new(path);
    if p.is_absolute() {
        filescope_core::path::RootRelativePath::from_absolute(p, root)
            .map(|r| r.as_str().to_owned())
            .unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    }
}

// ── napi-exported class (excluded from test builds) ──────────────────────────

/// JavaScript class wrapping the file-scopr import graph engine.
///
/// Construct with `new FileScope(options)` to build the graph, then
/// call query methods to compute affected sets.
#[cfg(not(test))]
#[napi_derive::napi]
pub struct FileScope {
    inner: FileScopeInner,
    /// Cached graph statistics returned from the constructor.
    graph_result: JsGraphResult,
}

#[cfg(not(test))]
#[napi_derive::napi]
impl FileScope {
    /// Builds the import graph from the provided options.
    ///
    /// When `include` is empty, files are discovered automatically via git.
    #[napi(constructor)]
    pub fn new(options: crate::conversions::JsGraphOptions) -> napi::Result<Self> {
        let config = options
            .config
            .map(filescope_core::config::FilescopeConfig::from);
        let input = BuildGraphInput {
            root: options.root,
            files: options.include,
            base_ref: None,
            config,
        };
        let (inner, graph_result) = FileScopeInner::build(input, &OsFs);
        Ok(Self {
            inner,
            graph_result,
        })
    }

    /// Returns the graph build statistics (file count, edge count, diagnostics).
    #[napi(getter)]
    pub fn graph(&self) -> JsGraphResult {
        self.graph_result.clone()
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

    /// Adds a directed edge between two files, auto-creating nodes if needed.
    ///
    /// Returns `this` for fluent chaining.
    #[napi]
    pub fn add_edge(&mut self, from: String, to: String) -> napi::Result<()> {
        self.inner.add_edge(&from, &to);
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
}

// ── Standalone napi-exported functions ────────────────────────────────────────

/// Returns the git repository root for a directory.
///
/// Walks up from `dir` to find the `.git` directory, then returns the
/// canonicalized working directory path. Throws if `dir` is not inside
/// a git repository.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_git_root(dir: String) -> napi::Result<String> {
    let root = GitSourceDiscovery::find_git_root(std::path::Path::new(&dir))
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
