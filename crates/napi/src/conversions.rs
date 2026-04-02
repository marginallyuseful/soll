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
    /// Optional glob pattern for identifying test files (e.g. `"**/*.test.ts"`).
    pub test_pattern: Option<String>,
}

/// A file in the affected set, as returned to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsAffectedFile {
    /// Git-root-relative file path.
    pub path: String,
    /// Whether this file is a test file.
    pub is_test_file: bool,
}

/// A specific test case affected by a change, at symbol granularity.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsAffectedTestCase {
    /// Path to the test file containing this test case.
    pub file_path: String,
    /// The test name string (e.g. the argument to `it()` or `test()`).
    pub test_name: String,
    /// The kind of test block: `"describe"`, `"it"`, or `"test"`.
    pub kind: String,
    /// Symbol names from affected files that this test case uses.
    pub affected_symbols: Vec<String>,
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
    /// Number of file nodes classified as test files.
    pub test_file_count: u32,
    /// Diagnostics produced during parsing and resolution.
    pub diagnostics: Vec<JsDiagnostic>,
}

/// Result of an affected-set computation, returned to JavaScript.
#[cfg_attr(not(test), napi_derive::napi(object))]
#[derive(Debug, Clone)]
pub struct JsAffectedResult {
    /// All affected files (changed + transitive dependents).
    pub affected_files: Vec<JsAffectedFile>,
    /// Affected test files only.
    pub affected_test_files: Vec<JsAffectedFile>,
    /// Diagnostics produced during computation.
    pub diagnostics: Vec<JsDiagnostic>,
}

/// Converts an internal [`Diagnostic`] into a JavaScript-friendly [`JsDiagnostic`].
impl From<&filescope_core::Diagnostic> for JsDiagnostic {
    fn from(diag: &filescope_core::Diagnostic) -> Self {
        Self {
            code: format!("{:?}", diag.code),
            message: diag.message.clone(),
            file: diag.file.clone(),
            help: diag.help.clone(),
        }
    }
}

/// Converts a [`DiagnosticBag`] into a vec of [`JsDiagnostic`].
pub fn diagnostics_to_js(bag: &filescope_core::DiagnosticBag) -> Vec<JsDiagnostic> {
    bag.diagnostics().iter().map(JsDiagnostic::from).collect()
}

/// Converts a [`TestCaseKind`] to its JavaScript string representation.
pub fn test_case_kind_to_string(kind: filescope_parser::types::TestCaseKind) -> String {
    match kind {
        filescope_parser::types::TestCaseKind::Describe => "describe".to_string(),
        filescope_parser::types::TestCaseKind::It => "it".to_string(),
        filescope_parser::types::TestCaseKind::Test => "test".to_string(),
    }
}
