//! napi-exported class for graph construction and querying.
//!
//! Exposes a `FileScope` class that holds the built import graph and
//! provides methods for querying affected files and test cases.
//! Each instance is self-contained with no module-level state.
//!
//! The inner pure-Rust struct [`FileScopeInner`] is also accessible
//! for unit testing without the napi runtime. The `#[napi]` wrapper
//! is excluded from test builds (`#[cfg(not(test))]`).

use std::path::PathBuf;

#[cfg(not(test))]
use filescope_core::vfs::OsFs;
use filescope_core::vfs::Vfs;
use filescope_discovery::{DiscoveryOptions, GitSourceDiscovery, SourceDiscovery};
use filescope_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult};
use filescope_resolver::composite_discovery::discover_topology_with_files;

use crate::conversions::{
    diagnostics_to_js, test_case_kind_to_string, JsAffectedFile, JsAffectedResult,
    JsAffectedTestCase, JsGraphResult,
};

/// Input for graph construction, used by both the napi wrapper and tests.
pub struct BuildGraphInput {
    /// Workspace root directory (absolute path).
    pub root: String,
    /// Explicit list of file paths to include in the graph.
    /// When empty, files are discovered automatically via git.
    pub files: Vec<String>,
    /// Optional glob pattern for test file detection override.
    pub test_pattern: Option<String>,
    /// Base ref for change detection (e.g., "main", "HEAD~1").
    /// When provided, the discovery layer computes changed files.
    pub base_ref: Option<String>,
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

        let (result, _timing) =
            FactsPipelineBuilder::new().build(&files, &root, &topology, vfs, None, None, None);

        let file_count = result.graph.node_count() as u32;
        let edge_count = result.graph.edge_count() as u32;
        let test_file_count = result.graph.nodes().filter(|n| n.is_test_file).count() as u32;
        let diagnostics = diagnostics_to_js(&result.diagnostics);

        let js_result = JsGraphResult {
            file_count,
            edge_count,
            test_file_count,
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
                is_test_file: node.is_test_file,
            })
            .collect();

        let affected_test_files: Vec<JsAffectedFile> = affected
            .test_files()
            .iter()
            .filter_map(|&id| self.result.graph.node(id))
            .map(|node| JsAffectedFile {
                path: node.path.as_str().to_owned(),
                is_test_file: true,
            })
            .collect();

        JsAffectedResult {
            affected_files,
            affected_test_files,
            diagnostics: diagnostics_to_js(&self.result.diagnostics),
        }
    }

    /// Returns only the affected test files for the given changed files.
    pub fn get_affected_tests(&self, changed_files: &[String]) -> JsAffectedResult {
        let result = self.get_affected_files(changed_files);
        JsAffectedResult {
            affected_files: result.affected_test_files.clone(),
            affected_test_files: result.affected_test_files,
            diagnostics: result.diagnostics,
        }
    }

    /// Returns affected test cases at symbol granularity.
    ///
    /// Changed file paths may be absolute or root-relative. Absolute paths
    /// are converted to root-relative before looking up in the interner.
    pub fn get_affected_test_cases(&self, changed_files: &[String]) -> Vec<JsAffectedTestCase> {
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

        let cases = affected.affected_test_cases(
            &self.result.parsed_files,
            &self.result.graph,
            &self.result.interner,
        );

        cases
            .into_iter()
            .map(|tc| {
                let symbol_names: Vec<String> = tc
                    .affected_symbols
                    .iter()
                    .map(|sym| self.result.interner.resolve(sym.0).to_string())
                    .collect();
                JsAffectedTestCase {
                    file_path: self
                        .result
                        .graph
                        .node(tc.file_id)
                        .map(|n| n.path.as_str().to_owned())
                        .unwrap_or_default(),
                    test_name: tc.test_name,
                    kind: test_case_kind_to_string(tc.kind),
                    affected_symbols: symbol_names,
                }
            })
            .collect()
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
        let input = BuildGraphInput {
            root: options.root,
            files: options.include,
            test_pattern: options.test_pattern,
            base_ref: None,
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

    /// Returns only the affected test files for the given changed files.
    #[napi]
    pub fn get_affected_tests(&self, changed_files: Vec<String>) -> JsAffectedResult {
        self.inner.get_affected_tests(&changed_files)
    }

    /// Returns affected test cases at symbol granularity.
    #[napi]
    pub fn get_affected_test_cases(&self, changed_files: Vec<String>) -> Vec<JsAffectedTestCase> {
        self.inner.get_affected_test_cases(&changed_files)
    }
}
