//! JNI bindings for FileScope's graph and affected-set API.
//!
//! Exposes `buildGraph`, `getAffectedFiles`, and `getAffectedTests` to JVM
//! consumers via JNI. Return types are JSON strings for simplicity in v1.
//!
//! # Architecture
//!
//! The crate follows the same pattern as `crates/napi/`: a pure-Rust inner
//! struct ([`FileScopeJni`]) holds the graph state and is testable without the
//! JNI runtime. The `#[no_mangle] extern "system"` functions wrap this struct
//! for JVM consumption, managing a global instance behind a mutex.
//!
//! # JVM API
//!
//! The JNI exports correspond to Java native methods on
//! `dev.filescope.FileScope`:
//!
//! ```java
//! public class FileScope {
//!     public static native String buildGraph(String root, String filesJson);
//!     public static native String getAffectedFiles(String changedFilesJson);
//!     public static native String getAffectedTests(String changedFilesJson, String testFilesJson);
//! }
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;

use filescope_core::path::{normalize_path, RootRelativePath};
#[cfg(not(test))]
use filescope_core::vfs::OsFs;
use filescope_core::vfs::Vfs;
use filescope_core::FileId;
use filescope_graph::affected::AffectedSet;
use filescope_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use filescope_graph::reducer::cache::ReducerCache;
use filescope_resolver::composite_discovery::discover_topology_with_files;
use filescope_resolver::extension_probing::build_extension_index;
use filescope_store::flat_file::FlatFileCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::CACHE_SCHEMA_VERSION;
use rustc_hash::FxHashSet;
use serde::Serialize;

/// JSON-serializable graph build result returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniGraphResult {
    /// Number of file nodes in the graph.
    pub file_count: u32,
    /// Number of directed edges in the graph.
    pub edge_count: u32,
    /// Diagnostics produced during parsing and resolution.
    pub diagnostics: Vec<JniDiagnostic>,
}

/// JSON-serializable diagnostic returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniDiagnostic {
    /// Machine-readable error code.
    pub code: String,
    /// Human-readable error message.
    pub message: String,
    /// Optional file path where the error originated.
    pub file: Option<String>,
}

/// JSON-serializable affected file returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniAffectedFile {
    /// Root-relative file path.
    pub path: String,
    /// Annotation keys present on this file's graph node.
    pub annotations: serde_json::Value,
}

/// JSON-serializable affected-set result returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniAffectedResult {
    /// All affected files (changed + transitive dependents).
    pub affected_files: Vec<JniAffectedFile>,
}

/// JSON-serializable affected-tests result returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniAffectedTestsResult {
    /// Test file paths that are in the affected set.
    pub affected_tests: Vec<String>,
}

/// Instance-based graph state for JNI consumers.
///
/// Holds the fully-built import graph and workspace root so that
/// `get_affected_files` and `get_affected_tests` can query it without
/// rebuilding. Mirrors [`FileScopeInner`] in `crates/napi/`.
pub struct FileScopeJni {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root.
    root: PathBuf,
}

impl FileScopeJni {
    /// Builds the import graph and returns a new instance.
    ///
    /// `root` is the workspace root directory. `files` are file paths to
    /// include. All filesystem access goes through `vfs`.
    pub fn build(root: &str, files: &[String], vfs: &dyn Vfs) -> (Self, JniGraphResult) {
        let root_path = PathBuf::from(root);
        let file_paths: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();

        // Build file_set before topology discovery so entry-point probing can
        // use O(1) set lookups instead of VFS is_file() calls.
        let mut file_set: FxHashSet<String> =
            FxHashSet::with_capacity_and_hasher(file_paths.len(), Default::default());
        for p in &file_paths {
            if let Some(rel) = RootRelativePath::from_absolute(&normalize_path(p), &root_path) {
                file_set.insert(rel.as_str().to_owned());
            }
        }

        let topology =
            discover_topology_with_files(&root_path, vfs, Some(&file_paths), Some(&file_set));

        let extension_index = build_extension_index(&file_set);

        let schema_version = CACHE_SCHEMA_VERSION.to_string();
        let cache_path = root_path.join(".filescope").join("cache.bin");
        let cache: Option<Arc<dyn FactsCache>> = FlatFileCache::open(&cache_path, &schema_version)
            .ok()
            .map(|c| Arc::new(c) as Arc<dyn FactsCache>);

        let mut reducer_cache = ReducerCache::new();
        let mut builder = FactsPipelineBuilder::new();
        if let Some(ref c) = cache {
            if let Some(interner) = c.take_interner() {
                builder = builder.with_base_interner(interner);
            }
            builder = builder.with_cache(c.clone());
        }

        let input = PipelineInput {
            files: &file_paths,
            root: &root_path,
            topology: &topology,
            vfs,
            file_set: Some(&file_set),
            extension_index: Some(&extension_index),
            cache_validator: None,
            index_sizes: None,
        };
        let (result, _timing) = builder.build(&input, &mut reducer_cache);

        let graph_result = to_graph_result(&result);

        let inner = Self {
            result,
            root: root_path,
        };
        (inner, graph_result)
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Changed file paths may be absolute or root-relative.
    pub fn get_affected_files(&self, changed_files: &[String]) -> JniAffectedResult {
        let affected = self.compute_affected(changed_files);

        let affected_files: Vec<JniAffectedFile> = affected
            .all_files()
            .iter()
            .filter_map(|&id| self.result.graph.node(id))
            .map(|node| JniAffectedFile {
                path: node.path.as_str().to_owned(),
                annotations: annotations_to_json(&node.annotations),
            })
            .collect();

        JniAffectedResult { affected_files }
    }

    /// Returns test files that are in the affected set.
    ///
    /// Computes the affected set from changed files, then intersects with
    /// the provided test file list.
    pub fn get_affected_tests(
        &self,
        changed_files: &[String],
        test_files: &[String],
    ) -> JniAffectedTestsResult {
        let affected = self.compute_affected(changed_files);

        let affected_tests: Vec<String> = test_files
            .iter()
            .filter(|test_path| {
                let lookup_key = to_root_relative(test_path, &self.root);
                self.result
                    .interner
                    .lookup(lookup_key.as_str())
                    .map(FileId::new)
                    .is_some_and(|id| affected.is_affected(id))
            })
            .cloned()
            .collect();

        JniAffectedTestsResult { affected_tests }
    }

    /// Computes the affected set from changed file paths.
    fn compute_affected(&self, changed_files: &[String]) -> AffectedSet {
        let changed_ids: Vec<FileId> = changed_files
            .iter()
            .filter_map(|path| {
                let lookup_key = to_root_relative(path, &self.root);
                self.result
                    .interner
                    .lookup(lookup_key.as_str())
                    .map(FileId::new)
            })
            .collect();

        AffectedSet::compute(&changed_ids, &self.result.graph)
    }
}

/// Convenience wrapper: builds graph and returns JSON string.
///
/// Used by tests and the JNI layer. Returns a JSON string with the graph
/// build result (file count, edge count, diagnostics).
pub fn build_graph_inner(root: &str, files: &[String], vfs: &dyn Vfs) -> String {
    let (_inner, result) = FileScopeJni::build(root, files, vfs);
    serde_json::to_string(&result).expect("JSON serialization must not fail")
}

/// Convenience wrapper: builds graph, computes affected set, returns JSON string.
pub fn get_affected_files_inner(
    root: &str,
    files: &[String],
    changed_files: &[String],
    vfs: &dyn Vfs,
) -> String {
    let (inner, _result) = FileScopeJni::build(root, files, vfs);
    let affected = inner.get_affected_files(changed_files);
    serde_json::to_string(&affected).expect("JSON serialization must not fail")
}

/// Convenience wrapper: builds graph, computes affected tests, returns JSON string.
pub fn get_affected_tests_inner(
    root: &str,
    files: &[String],
    changed_files: &[String],
    test_files: &[String],
    vfs: &dyn Vfs,
) -> String {
    let (inner, _result) = FileScopeJni::build(root, files, vfs);
    let affected = inner.get_affected_tests(changed_files, test_files);
    serde_json::to_string(&affected).expect("JSON serialization must not fail")
}

/// Converts a `GraphBuildResult` to a `JniGraphResult`.
fn to_graph_result(result: &GraphBuildResult) -> JniGraphResult {
    let diagnostics: Vec<JniDiagnostic> = result
        .diagnostics
        .diagnostics()
        .iter()
        .map(|d| JniDiagnostic {
            code: format!("{:?}", d.code),
            message: d.message.clone(),
            file: d.file.clone(),
        })
        .collect();

    JniGraphResult {
        file_count: result.graph.node_count() as u32,
        edge_count: result.graph.edge_count() as u32,
        diagnostics,
    }
}

/// Converts a file path to root-relative for interner lookup.
fn to_root_relative(path: &str, root: &Path) -> String {
    let p = Path::new(path);
    if p.is_absolute() {
        RootRelativePath::from_absolute(p, root)
            .map(|r| r.as_str().to_owned())
            .unwrap_or_else(|| path.to_owned())
    } else {
        path.to_owned()
    }
}

/// Converts annotations to a JSON object with keys only (values are opaque bytes).
fn annotations_to_json(
    annotations: &filescope_core::annotations::Annotations,
) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for entry in annotations.raw_entries() {
        map.insert(entry.key.clone(), serde_json::Value::Bool(true));
    }
    serde_json::Value::Object(map)
}

// ── JNI-exported functions (excluded from test builds) ───────────────────────

#[cfg(not(test))]
mod jni_exports {
    use std::sync::Mutex;

    use jni::objects::{JClass, JString};
    use jni::sys::jstring;
    use jni::JNIEnv;

    use super::*;

    /// Global instance of the graph, protected by a mutex.
    ///
    /// The JNI API uses a global instance pattern: `buildGraph` creates the
    /// instance, and `getAffectedFiles`/`getAffectedTests` query it. This
    /// avoids passing opaque pointers through the JVM layer.
    static INSTANCE: Mutex<Option<FileScopeJni>> = Mutex::new(None);

    /// JNI export: builds the graph and stores it in the global instance.
    ///
    /// Returns a JSON string with `{ fileCount, edgeCount, diagnostics }`.
    #[no_mangle]
    pub extern "system" fn Java_dev_filescope_FileScope_buildGraph<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        root: JString<'local>,
        files_json: JString<'local>,
    ) -> jstring {
        let root: String = env.get_string(&root).map(|s| s.into()).unwrap_or_default();
        let files_str: String = env
            .get_string(&files_json)
            .map(|s| s.into())
            .unwrap_or_default();
        let files: Vec<String> = serde_json::from_str(&files_str).unwrap_or_default();

        let (inner, result) = FileScopeJni::build(&root, &files, &OsFs);

        // Store the instance globally.
        if let Ok(mut guard) = INSTANCE.lock() {
            *guard = Some(inner);
        }

        let json = serde_json::to_string(&result).unwrap_or_default();
        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    /// JNI export: returns affected files as JSON.
    #[no_mangle]
    pub extern "system" fn Java_dev_filescope_FileScope_getAffectedFiles<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
    ) -> jstring {
        let changed_str: String = env
            .get_string(&changed_files_json)
            .map(|s| s.into())
            .unwrap_or_default();
        let changed: Vec<String> = serde_json::from_str(&changed_str).unwrap_or_default();

        let json = if let Ok(guard) = INSTANCE.lock() {
            if let Some(ref inner) = *guard {
                let result = inner.get_affected_files(&changed);
                serde_json::to_string(&result).unwrap_or_default()
            } else {
                r#"{"error":"graph not built"}"#.to_string()
            }
        } else {
            r#"{"error":"lock poisoned"}"#.to_string()
        };

        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    /// JNI export: returns affected test files as JSON.
    #[no_mangle]
    pub extern "system" fn Java_dev_filescope_FileScope_getAffectedTests<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
        test_files_json: JString<'local>,
    ) -> jstring {
        let changed_str: String = env
            .get_string(&changed_files_json)
            .map(|s| s.into())
            .unwrap_or_default();
        let test_str: String = env
            .get_string(&test_files_json)
            .map(|s| s.into())
            .unwrap_or_default();
        let changed: Vec<String> = serde_json::from_str(&changed_str).unwrap_or_default();
        let test_files: Vec<String> = serde_json::from_str(&test_str).unwrap_or_default();

        let json = if let Ok(guard) = INSTANCE.lock() {
            if let Some(ref inner) = *guard {
                let result = inner.get_affected_tests(&changed, &test_files);
                serde_json::to_string(&result).unwrap_or_default()
            } else {
                r#"{"error":"graph not built"}"#.to_string()
            }
        } else {
            r#"{"error":"lock poisoned"}"#.to_string()
        };

        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }
}
