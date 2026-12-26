//! Public types for the vitest-config crate.
//!
//! These types represent the structured extraction result from a Vitest
//! configuration file. They are designed to be serializable so the
//! `soll-facts` crate can cache them alongside other file-level facts.

use serde::{Deserialize, Serialize};

/// Default Vitest `include` globs, used when the config does not specify its own.
///
/// These are the patterns Vitest applies out-of-the-box when no `include` key
/// is present. Keeping them as a constant avoids duplicating this knowledge
/// across the codebase.
pub const DEFAULT_INCLUDE: &[&str] = &["**/*.{test,spec}.?(c|m)[jt]s?(x)"];

pub const DEFAULT_EXCLUDE: &[&str] = &["**/node_modules/**", "**/.git/**"];

pub const OPEN_INCLUDE: &str = "**/*.{js,jsx,ts,tsx,mjs,cjs,mts,cts}";

/// Structured extraction result from a Vitest configuration file.
///
/// A `VitestConfig` captures the statically-knowable file references and pattern
/// lists from a `vitest.config.{js,ts,mjs,mts}` file. It intentionally omits
/// dynamic values (computed paths, template literals, spread elements) — those
/// are recorded in [`VitestConfig::skipped`] instead.
///
/// Downstream consumers:
/// - `soll-facts` serialises this into the facts cache.
/// - `soll-graph` uses [`VitestConfig::file_refs`] to add edges to the import graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VitestConfig {
    /// Static file/package specifiers found in known configuration keys.
    ///
    /// Each entry maps a config option (e.g. [`ConfigOption::SetupFiles`]) to
    /// the resolved specifier string. These become edges in the Soll import graph.
    pub file_refs: Vec<ConfigFileRef>,

    /// Glob patterns that identify test files.
    ///
    /// When the config omits `include`, this field is populated with Vitest's
    /// built-in defaults (see [`DEFAULT_INCLUDE`]).
    pub include: Vec<String>,

    /// Glob patterns for paths Vitest should not consider as test files.
    ///
    /// Corresponds to the `exclude` Vitest config key.
    pub exclude: Vec<String>,

    /// Glob patterns for in-source tests (Vitest `includeSource` option).
    ///
    /// Files matching these patterns are scanned for `import.meta.vitest`
    /// blocks by Vitest's in-source test runner.
    pub include_source: Vec<String>,

    /// Glob patterns that identify benchmark files.
    ///
    /// Corresponds to the `benchmark.include` Vitest config key.
    pub benchmark_include: Vec<String>,

    /// Glob patterns for paths Vitest should not consider as benchmark files.
    ///
    /// Corresponds to the `benchmark.exclude` Vitest config key.
    pub benchmark_exclude: Vec<String>,

    /// Glob patterns that identify typecheck test files.
    ///
    /// Corresponds to the `typecheck.include` Vitest config key.
    pub typecheck_include: Vec<String>,

    /// Glob patterns for paths Vitest should not consider as typecheck test files.
    ///
    /// Corresponds to the `typecheck.exclude` Vitest config key.
    pub typecheck_exclude: Vec<String>,

    /// Path aliases declared in the Vitest `resolve.alias` config key.
    ///
    /// These map `find` patterns to `replacement` paths and are used by the
    /// `soll-resolver` crate to resolve aliased imports in test files.
    pub resolve_aliases: Vec<AliasEntry>,

    /// Path aliases declared in the Vitest `test.alias` config key.
    ///
    /// Vitest supports a separate alias table specifically for test resolution.
    /// These are separate from the Vite-level `resolve.alias` entries.
    pub test_aliases: Vec<AliasEntry>,

    pub projects: Vec<VitestConfig>,

    /// Config keys that were present but could not be statically extracted.
    ///
    /// Examples: a `setupFiles` entry that is a template literal, a
    /// `globalSetup` value that is a computed expression. Recording these lets
    /// callers audit coverage gaps without silently dropping information.
    pub skipped: Vec<SkippedConfigKey>,
}

impl soll_core::annotations::OrderedPayload for VitestConfig {}

/// Structured extraction result from a Vitest workspace configuration file.
///
/// A `VitestWorkspace` captures the statically-knowable project list from a
/// `vitest.workspace.{js,ts,json}` file. Workspaces can enumerate projects
/// either as glob strings or as inline project config objects.
///
/// Downstream consumers:
/// - `soll-facts` serialises this into the facts cache.
/// - `soll-graph` uses [`VitestWorkspace::project_globs`] to discover workspace
///   sub-projects and [`VitestWorkspace::inline_projects`] to inline their configs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VitestWorkspace {
    /// Glob patterns that expand to workspace project directories or config files.
    ///
    /// Each entry corresponds to a string element in the workspace array
    /// (e.g. `"packages/*"`, `"./apps/web"`).
    pub project_globs: Vec<String>,

    /// Inline project configs defined directly in the workspace array.
    ///
    /// When the workspace array contains an object literal instead of a string,
    /// it is extracted as a `VitestConfig` here. This allows monorepo workspaces
    /// to inline project configs without separate config files.
    pub inline_projects: Vec<VitestConfig>,

    /// Config keys that were present but could not be statically extracted.
    ///
    /// For example, a workspace entry that is a computed expression or spread
    /// element is recorded here rather than silently dropped.
    pub skipped: Vec<SkippedConfigKey>,
}

impl soll_core::annotations::OrderedPayload for VitestWorkspace {}

/// A single path alias mapping found in a Vitest config.
///
/// An `AliasEntry` pairs a `find` pattern (e.g. `"@app"`) with a
/// `replacement` path (e.g. `"./src"`). Both fields are stored as raw strings;
/// resolution to absolute paths is the responsibility of `soll-resolver`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AliasEntry {
    /// The alias pattern to match against import specifiers.
    ///
    /// May be a plain prefix (e.g. `"@app"`) or a regex string depending on
    /// how the Vitest config was authored.
    pub find: String,

    /// The path that `find` should be rewritten to during resolution.
    ///
    /// Stored verbatim — callers should resolve this relative to the config file
    /// directory before using it for file-system lookups.
    pub replacement: String,
}

/// A single static file or package reference found in a Vitest config option.
///
/// A `ConfigFileRef` pairs a config option kind (e.g. `SetupFiles`) with the
/// specifier string found at that position. For array-valued options (e.g.
/// `setupFiles`), one `ConfigFileRef` is emitted per array element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileRef {
    /// Which Vitest configuration option this reference came from.
    pub option: ConfigOption,

    /// The package name or file path string.
    ///
    /// Stored verbatim as it appears in the config — resolution to absolute
    /// paths is the responsibility of `soll-resolver`.
    pub specifier: String,
}

/// The Vitest configuration key that a [`ConfigFileRef`] or [`SkippedConfigKey`] originated from.
///
/// Each variant corresponds to a known Vitest config option that contains file
/// or package references. Representing these as an enum (rather than a raw
/// string) lets downstream code pattern-match on specific option kinds without
/// string comparisons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigOption {
    /// `test.setupFiles` — modules run before each test file.
    SetupFiles,
    /// `test.globalSetup` — module run once before all test suites.
    GlobalSetup,
    /// `test.environment` — the environment in which tests are run (e.g. `"node"`, `"jsdom"`).
    Environment,
    /// `test.snapshotSerializers` — extra snapshot serializers, one per entry.
    SnapshotSerializers,
    /// `test.coverage.provider` — the coverage instrumentation provider (e.g. `"v8"`, `"istanbul"`).
    CoverageProvider,
    /// `test.coverage.reporter` — coverage report format(s) (e.g. `"lcov"`, `"html"`), one per entry.
    CoverageReporter,
    /// `test.reporters` — test reporter packages, one per entry.
    Reporters,
    /// `test.typecheck.checker` — the type checker binary to use (e.g. `"tsc"`, `"vue-tsc"`).
    TypecheckChecker,
    /// `test.browser.provider` — the browser automation provider (e.g. `"playwright"`, `"webdriverio"`).
    BrowserProvider,
    /// The config takes a layer or its whole value from an export of the module in the specifier.
    ImportedConfig { export: String },
}

/// A config key that could not be statically extracted.
///
/// When a known Vitest config key is present but its value cannot be reduced to
/// a plain string (e.g. it is a template literal or a computed expression), the
/// key is recorded here so callers can log or audit the gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedConfigKey {
    /// The raw config key name (e.g. `"setupFiles"`, `"environment"`).
    pub option: String,

    /// Why the value could not be statically extracted.
    pub reason: SkipReason,
}

/// Reason a config value could not be statically extracted.
///
/// This enum exists so tooling can distinguish between different classes of
/// dynamic values — e.g. a computed property is fundamentally different from a
/// spread element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkipReason {
    /// The value is a computed expression (e.g. `process.env.RUNNER`).
    ComputedValue,
    /// A spread element was present in an array or object.
    SpreadElement,
    /// The value is a template literal (e.g. `` `${dir}/setup.js` ``).
    TemplateLiteral,
    /// An array contained non-string elements that cannot be statically resolved.
    NonStaticArray,
    ProjectPath,
    /// The include could not be read, so every source file below the config folder matches.
    OpenPattern,
}
