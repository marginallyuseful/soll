//! JSON output envelope types for the FileScope CLI.
//!
//! Every CLI command produces a structured JSON response via [`CliResponse<T>`].
//! This ensures that all consumers (scripts, CI, editor integrations) can parse
//! output predictably regardless of whether the command succeeded or failed.

use serde::Serialize;

/// Structured error entry in the JSON envelope.
///
/// Follows the source-located diagnostic format from tech-strategy.md.
/// Optional fields (`file`, `line`, `column`, `help`) are omitted from
/// serialised output when `None` to keep the wire format compact.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliError {
    /// Machine-readable error code (e.g. `"E001"`, `"W002"`).
    pub code: String,
    /// Human-readable description of the error.
    pub message: String,
    /// Source file the error originates from, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Line number within `file`, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// Column number within `file`, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column: Option<u32>,
    /// Optional actionable hint for the developer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
}

/// Performance breakdown for a single CLI invocation.
///
/// All fields default to `0`. Callers fill in the fields they measure;
/// unmeasured phases stay at zero so consumers can always deserialise
/// the full struct.
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    /// Wall-clock time for the entire command in milliseconds.
    pub total_ms: u64,
    /// Time spent in the parser phase in milliseconds.
    pub parse_ms: u64,
    /// Time spent in the resolver phase in milliseconds.
    pub resolve_ms: u64,
    /// Time spent constructing the import graph in milliseconds.
    pub graph_ms: u64,
}

/// Top-level JSON envelope returned by every CLI command.
///
/// `ok` is `true` when the command produced a usable result, even if
/// `errors` is non-empty (partial success). `ok` is `false` only on
/// hard failures where `data` cannot be produced.
///
/// Use [`CliResponse::ok`] for successful results and [`CliResponse::err`]
/// for hard failures; then call [`CliResponse::print`] to write the JSON
/// envelope to stdout.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CliResponse<T: Serialize> {
    /// Whether the command produced a usable result.
    pub ok: bool,
    /// The command's output payload, or `None` on hard failure.
    pub data: Option<T>,
    /// Diagnostic messages accumulated during the command.
    pub errors: Vec<CliError>,
    /// Performance breakdown for this invocation.
    pub timing: Timing,
}

impl<T: Serialize> CliResponse<T> {
    /// Constructs a successful response with data and optional soft errors.
    ///
    /// Use this when the command produced a result that consumers can act on,
    /// even if non-fatal warnings were generated.
    pub fn ok(data: T, errors: Vec<CliError>, timing: Timing) -> Self {
        Self {
            ok: true,
            data: Some(data),
            errors,
            timing,
        }
    }

    /// Constructs a hard-failure response with no data.
    ///
    /// Use this when the command cannot produce a usable result. `data` is
    /// set to `None` and `ok` is set to `false` so consumers can branch on
    /// the envelope without inspecting `errors`.
    pub fn err(errors: Vec<CliError>) -> Self {
        Self {
            ok: false,
            data: None,
            errors,
            timing: Timing::default(),
        }
    }

    /// Serialises the envelope to JSON and prints it to stdout.
    ///
    /// Panics if serialisation fails, which should never happen for well-formed
    /// `T` values — all fields are either primitives or serde-serialisable types.
    pub fn print(&self) {
        let json = serde_json::to_string(self).expect("CliResponse serialisation must not fail");
        println!("{json}");
    }
}
