//! napi-exported functions for graph construction and querying.
//!
//! Each exported function delegates to an inner pure-Rust function that
//! is also accessible for unit testing without the napi runtime.
//! The `#[napi]` wrappers are excluded from test builds (`#[cfg(not(test))]`)
//! to avoid linking against napi FFI symbols that are only available at
//! Node.js runtime.

use std::path::PathBuf;
use std::sync::Mutex;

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

/// Input for the internal graph-build function, used by both the napi
/// wrapper and unit tests.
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

/// Holds the graph build result together with the workspace root.
///
/// The root is needed to convert absolute changed-file paths to
/// root-relative paths for interner lookups (FileIds are root-relative).
struct BuildState {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root used for this build.
    root: PathBuf,
}

/// Module-level state holding the last built graph result and workspace root.
///
/// Stored so that `getAffectedFiles` and `getAffectedTestCases` can
/// operate on the graph built by the most recent `buildGraph` call
/// without requiring the caller to pass the graph back in.
static LAST_BUILD: Mutex<Option<BuildState>> = Mutex::new(None);

/// Core graph-building logic, independent of the napi runtime.
///
/// When `input.files` is non-empty, those files are used directly.
/// When `input.files` is empty, files are discovered automatically
/// via git (tracked files in CI, tracked + untracked locally).
/// The `vfs` parameter controls filesystem access for the graph
/// pipeline (discovery always uses the real filesystem).
/// Returns a [`JsGraphResult`] with node/edge counts and any
/// diagnostics collected.
pub fn build_graph_inner(input: BuildGraphInput, vfs: &dyn Vfs) -> JsGraphResult {
    let root = PathBuf::from(&input.root);

    let files: Vec<PathBuf> = if input.files.is_empty() {
        // Auto-discover files via git.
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

    match LAST_BUILD.lock() {
        Ok(mut guard) => {
            *guard = Some(BuildState {
                result,
                root: root.clone(),
            });
        }
        Err(e) => {
            eprintln!("filescope: failed to store graph state (mutex poisoned): {e}");
        }
    }

    JsGraphResult {
        file_count,
        edge_count,
        test_file_count,
        diagnostics,
    }
}

/// Core affected-files logic, independent of the napi runtime.
///
/// Changed file paths may be absolute or root-relative. Absolute paths
/// are converted to root-relative before looking up in the interner,
/// because FileIds are interned with root-relative keys.
pub fn get_affected_files_inner(changed_files: &[String]) -> Option<JsAffectedResult> {
    let guard = LAST_BUILD.lock().ok()?;
    let state = guard.as_ref()?;
    let build_result = &state.result;

    let changed_ids: Vec<filescope_core::FileId> = changed_files
        .iter()
        .filter_map(|path| {
            let lookup_key = to_root_relative(path, &state.root);
            build_result
                .interner
                .lookup(lookup_key.as_str())
                .map(filescope_core::FileId::new)
        })
        .collect();

    let affected =
        filescope_graph::affected::AffectedSet::compute(&changed_ids, &build_result.graph);

    let affected_files: Vec<JsAffectedFile> = affected
        .all_files()
        .iter()
        .filter_map(|&id| build_result.graph.node(id))
        .map(|node| JsAffectedFile {
            path: node.path.as_str().to_owned(),
            is_test_file: node.is_test_file,
        })
        .collect();

    let affected_test_files: Vec<JsAffectedFile> = affected
        .test_files()
        .iter()
        .filter_map(|&id| build_result.graph.node(id))
        .map(|node| JsAffectedFile {
            path: node.path.as_str().to_owned(),
            is_test_file: true,
        })
        .collect();

    Some(JsAffectedResult {
        affected_files,
        affected_test_files,
        diagnostics: diagnostics_to_js(&build_result.diagnostics),
    })
}

/// Core affected-tests logic (only test files in the affected set).
pub fn get_affected_tests_inner(changed_files: &[String]) -> Option<JsAffectedResult> {
    let result = get_affected_files_inner(changed_files)?;
    Some(JsAffectedResult {
        affected_files: result.affected_test_files.clone(),
        affected_test_files: result.affected_test_files,
        diagnostics: result.diagnostics,
    })
}

/// Core affected-test-cases logic at symbol granularity.
///
/// Changed file paths may be absolute or root-relative. Absolute paths
/// are converted to root-relative before looking up in the interner.
pub fn get_affected_test_cases_inner(changed_files: &[String]) -> Vec<JsAffectedTestCase> {
    let guard = LAST_BUILD.lock().ok();
    let guard = match guard.as_ref() {
        Some(g) => g,
        None => return vec![],
    };
    let state = match guard.as_ref() {
        Some(s) => s,
        None => return vec![],
    };
    let build_result = &state.result;

    let changed_ids: Vec<filescope_core::FileId> = changed_files
        .iter()
        .filter_map(|path| {
            let lookup_key = to_root_relative(path, &state.root);
            build_result
                .interner
                .lookup(lookup_key.as_str())
                .map(filescope_core::FileId::new)
        })
        .collect();

    let affected =
        filescope_graph::affected::AffectedSet::compute(&changed_ids, &build_result.graph);

    let cases = affected.affected_test_cases(
        &build_result.parsed_files,
        &build_result.graph,
        &build_result.interner,
    );

    cases
        .into_iter()
        .map(|tc| {
            let symbol_names: Vec<String> = tc
                .affected_symbols
                .iter()
                .map(|sym| build_result.interner.resolve(sym.0).to_string())
                .collect();
            JsAffectedTestCase {
                file_path: build_result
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

// ── napi-exported functions (excluded from test builds) ──────────────────────

/// Builds the import graph from the provided options.
///
/// When `include` is empty, files are discovered automatically via git.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn build_graph(options: crate::conversions::JsGraphOptions) -> napi::Result<JsGraphResult> {
    let input = BuildGraphInput {
        root: options.root,
        files: options.include,
        test_pattern: options.test_pattern,
        base_ref: None,
    };
    Ok(build_graph_inner(input, &OsFs))
}

/// Returns all files transitively affected by the given changed files.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_affected_files(changed_files: Vec<String>) -> napi::Result<JsAffectedResult> {
    get_affected_files_inner(&changed_files).ok_or_else(|| {
        napi::Error::from_reason("no graph built yet — call buildGraph first".to_string())
    })
}

/// Returns only the affected test files for the given changed files.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_affected_tests(changed_files: Vec<String>) -> napi::Result<JsAffectedResult> {
    get_affected_tests_inner(&changed_files).ok_or_else(|| {
        napi::Error::from_reason("no graph built yet — call buildGraph first".to_string())
    })
}

/// Returns affected test cases at symbol granularity.
#[cfg(not(test))]
#[napi_derive::napi]
pub fn get_affected_test_cases(
    changed_files: Vec<String>,
) -> napi::Result<Vec<crate::conversions::JsAffectedTestCase>> {
    Ok(get_affected_test_cases_inner(&changed_files))
}
