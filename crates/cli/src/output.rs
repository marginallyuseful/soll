//! JSON output envelope types for the Soll CLI.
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

/// Wall-clock duration for a single named reducer.
///
/// Appears inside [`ReducerGroupTiming::items`] to let consumers identify
/// which reducer consumed the most time within its group.
#[derive(Debug, Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ReducerTiming {
    /// Human-readable reducer name (e.g. `"ExtensionProbe"`, `"TestClassifier"`).
    pub name: String,
    /// Wall-clock duration for this reducer in milliseconds.
    pub ms: u64,
}

/// Aggregate timing for one group of reducers (specifier, graph, or enrichment).
///
/// `total_ms` is the sum of all `items[].ms` values. `items` is in insertion
/// order (the order reducers were added to the pipeline).
#[derive(Debug, Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ReducerGroupTiming {
    /// Total time across all reducers in this group in milliseconds.
    pub total_ms: u64,
    /// Per-reducer breakdown in insertion order.
    pub items: Vec<ReducerTiming>,
}

/// Per-file parse timing entry for files exceeding the p95 threshold.
///
/// Included in the `timing.parseProfile.outliers` array so consumers can
/// identify which files dominate parse time without external profiling.
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FileTimingEntry {
    /// Root-relative path of the parsed file.
    pub path: String,
    /// Wall-clock parse duration for this file in microseconds.
    pub duration_us: u64,
}

/// Aggregate per-file parse timing profile.
///
/// Provides percentile statistics and lists the files above the p95 threshold
/// so consumers can quickly spot parse-time outliers (e.g. bundled dist files).
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ParseProfile {
    /// Number of files that were parsed (extracted).
    pub file_count: u64,
    /// Median (p50) parse duration in microseconds.
    pub p50_us: u64,
    /// 95th-percentile parse duration in microseconds.
    pub p95_us: u64,
    /// Files whose parse duration exceeds p95, sorted descending by duration.
    pub outliers: Vec<FileTimingEntry>,
}

/// Cache performance breakdown for the facts collection phase.
///
/// Present in the timing envelope when the on-disk cache is enabled.
/// Omitted (null) when `--no-cache` is passed.
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FactsCacheTiming {
    /// Files loaded from cache by path alone (git-unchanged, no file I/O).
    pub tier1_hits: u64,
    /// Files loaded from cache by content hash match (file read + hash, no parse).
    pub tier2_hits: u64,
    /// Files fully parsed (cache miss or hash mismatch).
    pub misses: u64,
    /// Cache hit rate: (tier1_hits + tier2_hits) / total.
    pub hit_rate: f64,
    /// Wall-clock microseconds spent on cache reads.
    pub read_us: u64,
    /// Wall-clock microseconds spent on cache writes.
    pub write_us: u64,
}

/// Hierarchical performance breakdown for a single CLI invocation.
///
/// Replaces the former flat `Timing` struct with a per-phase breakdown.
/// All fields default to `0` / empty. Callers fill in the fields they measure;
/// unmeasured phases stay at zero so consumers can always deserialise the
/// full struct.
///
/// ## JSON shape
///
/// ```json
/// {
///   "timing": {
///     "totalMs": 14200,
///     "discoveryMs": 350,
///     "topologyMs": 40,
///     "factsMs": 12010,
///     "baseGraphMs": 5,
///     "specifierReducers": { "totalMs": 1200, "items": [...] },
///     "graphReducers":    { "totalMs": 0,    "items": [] },
///     "enrichmentReducers": { "totalMs": 80, "items": [...] },
///     "factCollectors": { "totalMs": 0, "items": [{ "name": "TestCase", "ms": 0 }] },
///     "affectedMs": 15
///   }
/// }
/// ```
#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Timing {
    /// Wall-clock time for the entire command in milliseconds.
    pub total_ms: u64,
    /// Time spent enumerating source files (git index read / dirwalk) in milliseconds.
    pub listing_ms: u64,
    /// Time spent computing changed files (tree diff against base ref) in milliseconds.
    pub diff_ms: u64,
    /// Time spent discovering workspace topology in milliseconds.
    pub topology_ms: u64,
    /// Time spent in `collect_facts` (parsing all source files) in milliseconds.
    pub facts_ms: u64,
    /// Time spent in the parallel parse sub-phase within `collect_facts` in milliseconds.
    pub facts_parallel_ms: u64,
    /// Time spent in the sequential merge sub-phase within `collect_facts` in milliseconds.
    pub facts_merge_ms: u64,
    /// Time spent constructing the base graph (nodes only) in milliseconds.
    pub base_graph_ms: u64,
    /// Per-reducer timing for the specifier-resolution phase.
    pub specifier_reducers: ReducerGroupTiming,
    /// Per-reducer timing for the graph-transform phase.
    pub graph_reducers: ReducerGroupTiming,
    /// Per-reducer timing for the enrichment phase.
    pub enrichment_reducers: ReducerGroupTiming,
    /// Per-collector timing from the fact collector pipeline.
    ///
    /// Each item corresponds to one registered [`FactCollector`] and carries
    /// the total wall-clock time that collector consumed across all files.
    /// Empty when no collectors are registered.
    pub fact_collectors: ReducerGroupTiming,
    /// Time spent computing the affected set (BFS over the graph) in milliseconds.
    pub affected_ms: u64,
    /// Per-file parse timing profile with p95 outliers.
    pub parse_profile: ParseProfile,
    /// Facts cache performance. `None` when caching is disabled (`--no-cache`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub facts_cache: Option<FactsCacheTiming>,
}

/// Output data for the `soll config` subcommand.
///
/// Shows the active configuration after merging `soll.toml` with
/// CLI flag overrides. Enables users to verify which provisions and
/// collectors are active.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigData {
    /// Path to the config file that was loaded, or `null` if using defaults.
    pub config_file: Option<String>,
    /// Active resolution settings after merging file + CLI flags.
    pub resolve: ResolveData,
    /// Active analysis settings after merging file + CLI flags.
    pub analysis: AnalysisData,
}

/// Resolution settings in the config command output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolveData {
    /// Whether file-relative import resolution is enabled.
    pub file_relative: bool,
    /// Whether tsconfig paths resolution is enabled.
    pub tsconfig_paths: bool,
    /// Whether workspace package resolution is enabled.
    pub workspaces: bool,
    /// Whether lockfile-based package resolution is enabled.
    pub package_manager: bool,
    /// Whether `#`-prefixed subpath import resolution is enabled.
    pub package_imports: bool,
}

/// Analysis settings in the config command output.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisData {
    /// Whether barrel file detection is enabled.
    pub barrels: bool,
    /// Whether bundler chunk overlay is enabled.
    pub bundler: bool,
    /// Whether browser-test edge restoration is enabled.
    pub browser_test: bool,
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

/// Per-invocation timing for the `soll strip` subcommand.
///
/// Smaller than the import-graph [`Timing`] struct because strip operates on
/// a single file pair and has no graph or store stages.
#[derive(Debug, Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StripTiming {
    /// Wall-clock time for the entire `strip` invocation in milliseconds.
    pub total_ms: u64,
    /// Time spent parsing both before and after sources in milliseconds.
    pub parse_ms: u64,
    /// Time spent in canonicalise + pair-walk + LCS in milliseconds.
    pub diff_ms: u64,
    /// Time spent in byte-range emit in milliseconds.
    pub emit_ms: u64,
}

/// Output payload for the `soll strip` subcommand.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripData {
    /// The path that was stripped (root-relative).
    pub path: String,
    /// The stripped output, as a UTF-8 string.
    ///
    /// Non-UTF-8 inputs are rejected at parse time, so the output is always
    /// valid UTF-8 by construction.
    pub stripped: String,
    /// Sum of byte-range lengths emitted from the after file.
    pub essential_bytes: u64,
    /// Total length of the stripped output in bytes.
    pub total_bytes: u64,
}

/// JSON envelope returned by `soll strip`.
///
/// Parallel to [`CliResponse<T>`] but uses [`StripTiming`] in place of the
/// import-graph [`Timing`] struct.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripCliResponse {
    pub ok: bool,
    pub data: Option<StripData>,
    pub errors: Vec<CliError>,
    pub timing: StripTiming,
}

impl StripCliResponse {
    /// Constructs a successful response.
    pub fn ok(data: StripData, timing: StripTiming) -> Self {
        Self {
            ok: true,
            data: Some(data),
            errors: Vec::new(),
            timing,
        }
    }

    /// Constructs a hard-failure response.
    pub fn err(errors: Vec<CliError>) -> Self {
        Self {
            ok: false,
            data: None,
            errors,
            timing: StripTiming::default(),
        }
    }

    /// Serialises the envelope to JSON and prints it to stdout.
    pub fn print(&self) {
        let json =
            serde_json::to_string(self).expect("StripCliResponse serialisation must not fail");
        println!("{json}");
    }
}
