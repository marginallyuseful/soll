//! JNI bindings for Soll's graph and affected-set API.
//!
//! Exposes `buildGraph`, `getAffectedFiles`, and `getAffectedTests` to JVM
//! consumers via JNI. Return types are JSON strings for simplicity in v1.
//!
//! # Architecture
//!
//! The crate follows the same pattern as `crates/napi/`: a pure-Rust inner
//! struct ([`SollJni`]) holds the graph state and is testable without the
//! JNI runtime. The `#[no_mangle] extern "system"` functions wrap this struct
//! for JVM consumption, managing a global instance behind a mutex.
//!
//! # JVM API
//!
//! The JNI exports correspond to Java native methods on
//! `dev.marginallyuseful.soll.Soll`:
//!
//! ```java
//! public class Soll {
//!     public static native String buildGraph(String root, String filesJson);
//!     public static native String getAffectedFiles(String changedFilesJson);
//!     public static native String getAffectedTests(String changedFilesJson, String testFilesJson);
//! }
//! ```

use rustc_hash::FxHashSet;
use serde::Serialize;
use soll_core::config::SollConfig;
use soll_core::path::{normalize_path, RootRelativePath};
#[cfg(not(test))]
use soll_core::vfs::OsFs;
use soll_core::vfs::Vfs;
use soll_core::FileId;
use soll_discovery::GitSourceDiscovery;
use soll_graph::affected::{AffectedSet, SelectionTask};
use soll_graph::compose::compose_pipeline;
use soll_graph::directory_dependents::DirectoryDependents;
use soll_graph::facts_pipeline::{FactsPipelineBuilder, GraphBuildResult, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use soll_plugin::registry::PluginRegistry;
use soll_resolver::composite_discovery::discover_topology_with_files;
use soll_resolver::extension_probing::build_extension_index;
use std::path::{Path, PathBuf};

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

/// JSON-serializable changed Bazel file returned to JVM consumers.
///
/// Has the shape of `bazelChanges` in the CLI output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniBazelChange {
    /// The repo-relative path of the changed file.
    pub path: String,
    /// `"build"`, `"workspace"` or `"macro"`.
    pub kind: &'static str,
    /// The Bazel package directory relative to the repository root, without
    /// a leading `//` and without a trailing `/`. Empty for the root.
    pub package: String,
}

impl From<&soll_lockfile::manifest::BazelChange> for JniBazelChange {
    fn from(change: &soll_lockfile::manifest::BazelChange) -> Self {
        JniBazelChange {
            path: change.path.clone(),
            kind: change.kind.as_str(),
            package: change.package.clone(),
        }
    }
}

/// JSON-serializable affected-set result returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniAffectedResult {
    /// All affected files (changed + transitive dependents).
    pub affected_files: Vec<JniAffectedFile>,
    /// The Bazel files among the changed files, sorted by path. Empty when
    /// no Bazel file changed. Filled for every task.
    pub bazel_changes: Vec<JniBazelChange>,
}

/// JSON-serializable affected-tests result returned to JVM consumers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JniAffectedTestsResult {
    /// Test file paths that are in the affected set.
    pub affected_tests: Vec<String>,
    /// The Bazel files among the changed files, sorted by path. Empty when
    /// no Bazel file changed. A changed Bazel file selects no test under the
    /// `test` task, so a consumer that runs tests with Bazel reads this list.
    pub bazel_changes: Vec<JniBazelChange>,
}

/// Instance-based graph state for JNI consumers.
///
/// Holds the fully-built import graph and workspace root so that
/// `get_affected_files` and `get_affected_tests` can query it without
/// rebuilding. Mirrors [`SollInner`] in `crates/napi/`.
pub struct SollJni {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root.
    root: PathBuf,
    /// Resolved `soll.toml` configuration, used to gate F-1 manifest-deopt
    /// auto-detection (`config.affected.manifest_deopt`).
    config: SollConfig,
}

impl SollJni {
    /// Builds the import graph and returns a new instance.
    ///
    /// `root` is the workspace root directory. `files` are file paths to
    /// include. All filesystem access goes through `vfs`.
    ///
    /// Returns `Err` with the parse message when `soll.toml` under `root` does
    /// not parse.
    pub fn build(
        root: &str,
        files: &[String],
        vfs: &dyn Vfs,
    ) -> Result<(Self, JniGraphResult), String> {
        let root_path = PathBuf::from(root);
        let (config, warnings) = SollConfig::load_or_default(&root_path, vfs)?;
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

        let plugin_registry = PluginRegistry::new().with_defaults();
        let fact_registry = plugin_registry.build_fact_registry();
        let pipeline = compose_pipeline(&SollConfig::default(), plugin_registry.build_reducers());

        let mut reducer_cache = ReducerCache::new();
        let builder = FactsPipelineBuilder::new()
            .with_registry(fact_registry)
            .with_pipeline(pipeline);

        let input = PipelineInput {
            files: &file_paths,
            root: &root_path,
            topology: &topology,
            vfs,
            file_set: Some(&file_set),
            extension_index: Some(&extension_index),
            cache_validator: None,
            index_sizes: None,
            blob_cache: None,
            resolved_manifest: None,
            source_hash: None,
        };
        let (result, _timing) = builder.build(&input, &mut reducer_cache);

        let graph_result = to_graph_result(&result);
        for warning in warnings {
            eprintln!("{warning}");
        }

        let inner = Self {
            result,
            root: root_path,
            config,
        };
        Ok((inner, graph_result))
    }

    /// Returns all files transitively affected by the given changed files.
    ///
    /// Changed file paths may be absolute or root-relative.
    pub fn get_affected_files(
        &self,
        changed_files: &[String],
        task: SelectionTask,
    ) -> JniAffectedResult {
        let affected = self.compute_affected(changed_files, task);

        let affected_files: Vec<JniAffectedFile> = affected
            .all_files()
            .iter()
            .filter_map(|&id| self.result.graph.node(id))
            .map(|node| JniAffectedFile {
                path: node.path.as_str().to_owned(),
                annotations: annotations_to_json(&node.annotations),
            })
            .collect();

        JniAffectedResult {
            affected_files,
            bazel_changes: self.bazel_changes(changed_files),
        }
    }

    /// Returns test files that are in the affected set.
    ///
    /// Computes the affected set from changed files with
    /// [`SelectionTask::Test`], then intersects with the provided test file
    /// list. The caller does not choose the task.
    pub fn get_affected_tests(
        &self,
        changed_files: &[String],
        test_files: &[String],
    ) -> JniAffectedTestsResult {
        let affected = self.compute_affected(changed_files, SelectionTask::Test);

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

        JniAffectedTestsResult {
            affected_tests,
            bazel_changes: self.bazel_changes(changed_files),
        }
    }

    /// Returns the affected tests when `task_name` names the test task.
    ///
    /// Test selection uses [`SelectionTask::Test`] only. Any other task name
    /// gives an error, so a caller never gets a selection for another task.
    pub fn get_affected_tests_for_task(
        &self,
        changed_files: &[String],
        test_files: &[String],
        task_name: &str,
    ) -> Result<JniAffectedTestsResult, String> {
        match task_name.parse::<SelectionTask>()? {
            SelectionTask::Test => Ok(self.get_affected_tests(changed_files, test_files)),
            SelectionTask::Typecheck => Err(format!(
                "getAffectedTestsForTask selects tests with the `test` task only, got `{task_name}`"
            )),
        }
    }

    fn bazel_changes(&self, changed_files: &[String]) -> Vec<JniBazelChange> {
        let root_relative: Vec<PathBuf> = changed_files
            .iter()
            .map(|p| PathBuf::from(to_root_relative(p, &self.root)))
            .collect();
        let changes = soll_lockfile::manifest::bazel_changes(&root_relative, &|dir| {
            soll_lockfile::manifest::is_bazel_package_dir(&self.root, dir)
        });
        changes.iter().map(JniBazelChange::from).collect()
    }

    /// Computes the affected set from changed file paths.
    ///
    /// F-1: also auto-detects dependency-manifest changes among
    /// `changed_files` (lockfiles, package.json, ...), diffing or
    /// conservatively deopting them. The manifest resolver
    /// (`soll_lockfile::manifest::resolve_manifest_changes`) and deopt-SCOPE
    /// resolution (`AffectedSet::apply_deopts`) are shared verbatim with the
    /// CLI and napi paths, so all three select the same files for a given
    /// diff/deopt. Base pre-image SELECTION, however, is context-specific:
    /// the CLI reads `--base`/`HEAD` (with a `~1` degenerate fallback), while
    /// napi and jni read the merge-base with the default branch (also with a
    /// `~1` degenerate fallback) -- see `resolve_manifest_changes`.
    fn compute_affected(&self, changed_files: &[String], task: SelectionTask) -> AffectedSet {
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

        let (changed_packages, deopts) = self.resolve_manifest_changes(changed_files);
        let mut affected = AffectedSet::compute_with_deps(
            &changed_ids,
            &changed_packages,
            &self.result.graph,
            task,
        );
        let changed_relative: Vec<String> = changed_files
            .iter()
            .map(|path| to_root_relative(path, &self.root))
            .collect();
        DirectoryDependents::of(&self.result.graph).add_readers_of_changed(
            &mut affected,
            &self.result.graph,
            &self.result.interner,
            &changed_relative,
            task,
        );
        affected.apply_deopts_with_packages(
            &self.result.graph,
            &deopts,
            &|dir| soll_lockfile::manifest::is_bazel_package_dir(&self.root, dir),
            task,
        );
        affected
    }

    /// Resolves changed external packages and conservative-deopt records by
    /// auto-detecting dependency-manifest changes among `changed_files`.
    /// Mirrors `SollInner::resolve_manifest_changes` in `crates/napi/`.
    fn resolve_manifest_changes(
        &self,
        changed_files: &[String],
    ) -> (
        std::collections::HashSet<String>,
        Vec<soll_lockfile::manifest::Deopt>,
    ) {
        if !self.config.affected.manifest_deopt {
            return (std::collections::HashSet::new(), Vec::new());
        }

        let manifest_paths: Vec<PathBuf> = changed_files
            .iter()
            .map(|p| PathBuf::from(to_root_relative(p, &self.root)))
            .filter(|p| soll_lockfile::manifest::classify(p).is_some())
            .collect();

        if manifest_paths.is_empty() {
            return (std::collections::HashSet::new(), Vec::new());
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
}

/// Convenience wrapper: builds graph and returns JSON string.
///
/// Used by tests and the JNI layer. Returns a JSON string with the graph
/// build result (file count, edge count, diagnostics). Returns
/// `{"error": message}` when `soll.toml` does not parse.
pub fn build_graph_inner(root: &str, files: &[String], vfs: &dyn Vfs) -> String {
    match SollJni::build(root, files, vfs) {
        Ok((_inner, result)) => {
            soll_core::json::to_string(&result).expect("JSON serialization must not fail")
        }
        Err(message) => error_json(&message),
    }
}

/// Convenience wrapper: builds graph, computes affected set, returns JSON string.
///
/// Returns `{"error": message}` when `soll.toml` does not parse.
pub fn get_affected_files_inner(
    root: &str,
    files: &[String],
    changed_files: &[String],
    vfs: &dyn Vfs,
) -> String {
    match SollJni::build(root, files, vfs) {
        Ok((inner, _result)) => {
            let affected = inner.get_affected_files(changed_files, SelectionTask::default());
            soll_core::json::to_string(&affected).expect("JSON serialization must not fail")
        }
        Err(message) => error_json(&message),
    }
}

/// Convenience wrapper: builds graph, computes affected tests, returns JSON string.
///
/// Returns `{"error": message}` when `soll.toml` does not parse.
pub fn get_affected_tests_inner(
    root: &str,
    files: &[String],
    changed_files: &[String],
    test_files: &[String],
    vfs: &dyn Vfs,
) -> String {
    match SollJni::build(root, files, vfs) {
        Ok((inner, _result)) => {
            let affected = inner.get_affected_tests(changed_files, test_files);
            soll_core::json::to_string(&affected).expect("JSON serialization must not fail")
        }
        Err(message) => error_json(&message),
    }
}

fn error_json(message: &str) -> String {
    soll_core::json::to_string(&serde_json::json!({ "error": message })).unwrap_or_default()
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
fn annotations_to_json(annotations: &soll_core::annotations::Annotations) -> serde_json::Value {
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
    static INSTANCE: Mutex<Option<SollJni>> = Mutex::new(None);

    /// JNI export: builds the graph and stores it in the global instance.
    ///
    /// Returns a JSON string with `{ fileCount, edgeCount, diagnostics }`.
    /// Returns `{"error": message}` and clears the global instance when
    /// `soll.toml` does not parse.
    #[no_mangle]
    pub extern "system" fn Java_dev_marginallyuseful_soll_Soll_buildGraph<'local>(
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

        let json = match SollJni::build(&root, &files, &OsFs) {
            Ok((inner, result)) => {
                if let Ok(mut guard) = INSTANCE.lock() {
                    *guard = Some(inner);
                }
                soll_core::json::to_string(&result).unwrap_or_default()
            }
            Err(message) => {
                if let Ok(mut guard) = INSTANCE.lock() {
                    *guard = None;
                }
                error_json(&message)
            }
        };
        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    fn read_string(env: &mut JNIEnv<'_>, value: &JString<'_>) -> String {
        env.get_string(value).map(|s| s.into()).unwrap_or_default()
    }

    fn read_string_list(env: &mut JNIEnv<'_>, value: &JString<'_>) -> Vec<String> {
        serde_json::from_str(&read_string(env, value)).unwrap_or_default()
    }

    fn with_instance(query: impl FnOnce(&SollJni) -> String) -> String {
        match INSTANCE.lock() {
            Ok(guard) => match guard.as_ref() {
                Some(inner) => query(inner),
                None => r#"{"error":"graph not built"}"#.to_string(),
            },
            Err(_) => r#"{"error":"lock poisoned"}"#.to_string(),
        }
    }

    fn with_task(task_name: &str, query: impl FnOnce(&SollJni, SelectionTask) -> String) -> String {
        match task_name.parse::<SelectionTask>() {
            Ok(task) => with_instance(|inner| query(inner, task)),
            Err(message) => error_json(&message),
        }
    }

    fn to_jstring(env: &JNIEnv<'_>, json: String) -> jstring {
        env.new_string(json)
            .map(|s| s.into_raw())
            .unwrap_or(std::ptr::null_mut())
    }

    /// JNI export: returns affected files as JSON.
    #[no_mangle]
    pub extern "system" fn Java_dev_marginallyuseful_soll_Soll_getAffectedFiles<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
    ) -> jstring {
        let changed = read_string_list(&mut env, &changed_files_json);
        let json = with_instance(|inner| {
            let result = inner.get_affected_files(&changed, SelectionTask::default());
            soll_core::json::to_string(&result).unwrap_or_default()
        });
        to_jstring(&env, json)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_marginallyuseful_soll_Soll_getAffectedFilesForTask<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
        task: JString<'local>,
    ) -> jstring {
        let changed = read_string_list(&mut env, &changed_files_json);
        let task_name = read_string(&mut env, &task);
        let json = with_task(&task_name, |inner, task| {
            let result = inner.get_affected_files(&changed, task);
            soll_core::json::to_string(&result).unwrap_or_default()
        });
        to_jstring(&env, json)
    }

    #[no_mangle]
    pub extern "system" fn Java_dev_marginallyuseful_soll_Soll_getAffectedTestsForTask<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
        test_files_json: JString<'local>,
        task: JString<'local>,
    ) -> jstring {
        let changed = read_string_list(&mut env, &changed_files_json);
        let test_files = read_string_list(&mut env, &test_files_json);
        let task_name = read_string(&mut env, &task);
        let json = with_instance(|inner| {
            match inner.get_affected_tests_for_task(&changed, &test_files, &task_name) {
                Ok(result) => soll_core::json::to_string(&result).unwrap_or_default(),
                Err(message) => error_json(&message),
            }
        });
        to_jstring(&env, json)
    }

    /// JNI export: returns affected test files as JSON.
    #[no_mangle]
    pub extern "system" fn Java_dev_marginallyuseful_soll_Soll_getAffectedTests<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        changed_files_json: JString<'local>,
        test_files_json: JString<'local>,
    ) -> jstring {
        let changed = read_string_list(&mut env, &changed_files_json);
        let test_files = read_string_list(&mut env, &test_files_json);
        let json = with_instance(|inner| {
            let result = inner.get_affected_tests(&changed, &test_files);
            soll_core::json::to_string(&result).unwrap_or_default()
        });
        to_jstring(&env, json)
    }
}
