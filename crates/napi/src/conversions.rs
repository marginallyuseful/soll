//! Type conversions between Rust graph types and napi-rs JavaScript values.
//!
//! Defines the JS-facing types decorated with `#[napi(object)]` and
//! implements `From` conversions from the internal Rust types. These
//! types form the public API contract of the Node.js addon.
//!
//! Types are decorated with `#[napi(object)]` only in non-test builds to
//! avoid pulling in napi FFI symbols when running unit tests.

/// Options for building the import graph from JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsGraphOptions {
    /// Workspace root directory (absolute path).
    pub root: String,
    /// Glob patterns for files to include in the graph.
    pub include: Vec<String>,
    /// Optional pipeline configuration.
    ///
    /// When provided, controls which provisions and collectors are active.
    /// When `None`, auto-loads from `soll.toml` at the workspace root.
    pub config: Option<JsSollConfig>,
    /// Optional list of provision names to enable before graph construction.
    ///
    /// Each name is passed to [`SollConfig::enable_provision`], turning on the
    /// corresponding reducer or analysis feature. Names use kebab-case
    /// (e.g. `"bundler"`, `"browser-test"`).
    pub enable: Option<Vec<String>>,
}

/// Options for the `addNode` NAPI method.
///
/// Specifies which plugin owns the node and optional annotation metadata
/// to attach.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsAddNodeOptions {
    /// Plugin name that owns this node (e.g. `"browser-test"`).
    pub plugin: String,
    /// Optional string annotations to attach to the node.
    ///
    /// Keys are annotation names, values are string payloads serialized
    /// with [`TypeTag::String`].
    pub annotations: Option<std::collections::HashMap<String, String>>,
}

/// Options for the `addEdge` NAPI method when tracking plugin mutations.
///
/// When `plugin` is provided, the edge is recorded in the plugin's mutation
/// set for later persistence via [`commit`].
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsAddEdgeOptions {
    /// Plugin name that owns this edge (e.g. `"browser-test"`).
    ///
    /// When `None`, the edge is added to the graph but not tracked
    /// for plugin persistence.
    pub plugin: Option<String>,
}

/// JavaScript-facing pipeline configuration.
///
/// Maps to [`SollConfig`] on the Rust side. Fields use camelCase
/// for JavaScript convention. All fields are optional — missing fields
/// use the default values from [`SollConfig::default()`].
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsSollConfig {
    /// Resolution settings.
    pub resolve: Option<JsResolveConfig>,
    /// Analysis settings.
    pub analysis: Option<JsAnalysisConfig>,
}

/// JavaScript-facing resolution configuration.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsResolveConfig {
    /// Enable file-relative import resolution.
    pub file_relative: Option<bool>,
    /// Enable tsconfig paths resolution.
    pub tsconfig_paths: Option<bool>,
    /// Enable workspace package resolution.
    pub workspaces: Option<bool>,
    /// Enable lockfile-based package resolution.
    pub package_manager: Option<bool>,
    /// Enable `#`-prefixed subpath import resolution via `package.json` `imports`.
    pub package_imports: Option<bool>,
}

/// JavaScript-facing analysis configuration.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsAnalysisConfig {
    /// Enable barrel file detection.
    pub barrels: Option<bool>,
    /// Enable chunk node restoration from bundler plugin store.
    pub bundler: Option<bool>,
    /// Enable test-to-chunk edge restoration from browser-test plugin store.
    pub browser_test: Option<bool>,
}

/// A single annotation entry on a graph node, as returned to JavaScript.
///
/// Annotations are typed key-value metadata attached to file nodes during
/// graph construction (e.g. barrel classification). The `value` field contains
/// the raw postcard-serialised bytes; consumers that know the schema for a
/// given `key` can deserialise them with the appropriate type.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsAnnotation {
    /// Human-readable annotation key (e.g. `"barrel"`, `"symbols"`).
    pub key: String,
    /// Postcard-serialised value bytes. Opaque to this layer.
    pub value: Vec<u8>,
}

/// A file in the affected set, as returned to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsAffectedFile {
    /// Git-root-relative file path.
    pub path: String,
    /// All annotations attached to this file's graph node.
    ///
    /// Each entry carries the raw postcard-serialised bytes for a single
    /// annotation key. Consumers that understand a specific key (e.g.
    /// `"barrel"`) can deserialise the bytes with the appropriate type.
    /// Unknown keys can be safely ignored.
    pub annotations: Vec<JsAnnotation>,
}

/// A diagnostic message surfaced to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsDiagnostic {
    /// Machine-readable error code (e.g. `"CycleDetected"`).
    pub code: String,
    /// Human-readable error message.
    pub message: String,
    /// Optional file path where the error originated.
    pub file: Option<String>,
    /// Optional suggestion for fixing the issue.
    pub help: Option<String>,
}

/// Result of building the import graph, returned to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsGraphResult {
    /// Number of file nodes in the graph.
    pub file_count: u32,
    /// Number of directed edges in the graph.
    pub edge_count: u32,
    /// Diagnostics produced during parsing and resolution.
    pub diagnostics: Vec<JsDiagnostic>,
}

/// Result of an affected-set computation, returned to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsAffectedResult {
    /// All affected files (changed + transitive dependents).
    pub affected_files: Vec<JsAffectedFile>,
    /// Diagnostics produced during computation.
    pub diagnostics: Vec<JsDiagnostic>,
}

/// A parsed `@soll-generated` header block, as returned to JavaScript.
///
/// Contains the source entrypoints and input hash extracted from the header
/// comment at the top of a generated dist file. Used by `getGeneratedHeader`
/// to expose header state to JS callers.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsParsedHeader {
    /// Root-relative source paths from `@soll-source` lines.
    pub sources: Vec<String>,
    /// Hex hash from the `@soll-hash` line, or `None` if absent.
    pub hash: Option<String>,
}

/// Converts an internal [`Diagnostic`] into a JavaScript-friendly [`JsDiagnostic`].
impl From<&soll_core::Diagnostic> for JsDiagnostic {
    fn from(diag: &soll_core::Diagnostic) -> Self {
        Self {
            code: format!("{:?}", diag.code),
            message: diag.message.clone(),
            file: diag.file.clone(),
            help: diag.help.clone(),
        }
    }
}

/// Converts a [`DiagnosticBag`] into a vec of [`JsDiagnostic`].
pub fn diagnostics_to_js(bag: &soll_core::DiagnosticBag) -> Vec<JsDiagnostic> {
    bag.diagnostics().iter().map(JsDiagnostic::from).collect()
}

/// A resolved import statement, as returned by `getFileFacts`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsResolvedImport {
    /// The original import specifier string (e.g. `"./utils"` or `"react"`).
    pub specifier: String,
    /// Root-relative path to the resolved file, or `None` for external/unresolved imports.
    pub resolved_path: Option<String>,
    /// Package name for external imports (e.g. `"react"`), or `None` otherwise.
    pub external_package: Option<String>,
    /// Classification of the import: `"resolved"`, `"unresolved"`, `"external"`,
    /// `"type_only"`, `"dynamic"`, or `"side_effect"`.
    pub kind: String,
    /// Whether this import is `import type { … }` or `import { type … }`.
    pub is_type_only: bool,
}

/// A single export declaration, as returned by `getFileFacts`.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsExportRecord {
    /// Export kind: `"named"`, `"default"`, `"re_export_named"`,
    /// `"re_export_wildcard"`, or `"re_export_namespace"`.
    pub kind: String,
    /// Exported binding names (the names visible to importers).
    pub names: Vec<String>,
    /// Source specifier for re-exports; `None` for local exports.
    pub source: Option<String>,
    /// Whether this is `export type { … }`.
    pub is_type_only: bool,
}

/// One entry in the `getFileFacts` result, parallel to the input `paths` array.
///
/// `status == "ok"` means the file was found and parsed successfully.
/// `status == "not_found"` means the file does not exist on disk; `imports`,
/// `exports`, and `annotations` are always empty in that case.
///
/// `path` is always normalised to the workspace-root-relative form regardless
/// of the input shape (absolute or relative).
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq)]
pub struct JsFileFactsEntry {
    /// `"ok"` or `"not_found"`.
    pub status: String,
    /// Workspace-root-relative path of the file.
    pub path: String,
    /// Resolved imports for this file. Empty when `status == "not_found"`.
    pub imports: Vec<JsResolvedImport>,
    /// Exports for this file. Empty when `status == "not_found"`.
    pub exports: Vec<JsExportRecord>,
    /// Raw postcard-serialised annotation entries. Empty when `status == "not_found"`.
    pub annotations: Vec<JsAnnotation>,
    /// Diagnostics emitted while parsing the file and resolving its imports.
    ///
    /// Includes parser errors (e.g. syntax errors), I/O errors that did not
    /// abort extraction, and informational diagnostics produced by reducers
    /// during specifier resolution. May be non-empty even when `status == "ok"`.
    pub diagnostics: Vec<JsDiagnostic>,
}

/// Converts a [`JsSollConfig`] to a [`SollConfig`].
///
/// Missing fields fall back to their default values from
/// [`SollConfig::default()`].
impl From<JsSollConfig> for soll_core::config::SollConfig {
    fn from(js: JsSollConfig) -> Self {
        let defaults = Self::default();
        let resolve = if let Some(r) = js.resolve {
            soll_core::config::ResolveConfig {
                file_relative: r.file_relative.unwrap_or(defaults.resolve.file_relative),
                tsconfig_paths: r.tsconfig_paths.unwrap_or(defaults.resolve.tsconfig_paths),
                workspaces: r.workspaces.unwrap_or(defaults.resolve.workspaces),
                package_manager: r
                    .package_manager
                    .unwrap_or(defaults.resolve.package_manager),
                package_imports: r
                    .package_imports
                    .unwrap_or(defaults.resolve.package_imports),
            }
        } else {
            defaults.resolve
        };
        let analysis = if let Some(a) = js.analysis {
            soll_core::config::AnalysisConfig {
                barrels: a.barrels.unwrap_or(defaults.analysis.barrels),
                rust_test_filters: defaults.analysis.rust_test_filters,
                bundler: a.bundler.unwrap_or(defaults.analysis.bundler),
                browser_test: a.browser_test.unwrap_or(defaults.analysis.browser_test),
            }
        } else {
            defaults.analysis
        };
        Self {
            resolve,
            analysis,
            cache: defaults.cache,
            plugins: defaults.plugins,
        }
    }
}
