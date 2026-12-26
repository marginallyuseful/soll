//! Public types for the jest-config crate.
//!
//! These types represent the structured extraction result from a Jest
//! configuration file. They are designed to be serializable so the
//! `soll-facts` crate can cache them alongside other file-level facts.

use serde::{Deserialize, Serialize};

/// Default Jest `testMatch` globs, used when the config does not specify its own.
///
/// These are the patterns Jest applies out-of-the-box when no `testMatch` key
/// is present. Keeping them as a constant avoids duplicating this knowledge
/// across the codebase.
pub const DEFAULT_TEST_MATCH: &[&str] = &[
    "**/__tests__/**/*.[jt]s?(x)",
    "**/?(*.)+(spec|test).[jt]s?(x)",
];

/// Structured extraction result from a Jest configuration file.
///
/// A `JestConfig` captures the statically-knowable file references and pattern
/// lists from a Jest config. It intentionally omits dynamic values (computed
/// paths, template literals, spread elements) — those are recorded in
/// [`JestConfig::skipped`] instead.
///
/// Downstream consumers:
/// - `soll-facts` serialises this into the facts cache.
/// - `soll-graph` uses [`JestConfig::file_refs`] to add edges to the import graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JestConfig {
    /// Static file/package specifiers found in known configuration keys.
    ///
    /// Each entry maps a config option (e.g. [`ConfigOption::Preset`]) to the
    /// resolved specifier string. These become edges in the Soll import graph.
    pub file_refs: Vec<ConfigFileRef>,

    /// Glob patterns that identify test files.
    ///
    /// When the config omits `testMatch`, this field is populated with Jest's
    /// built-in defaults (see [`DEFAULT_TEST_MATCH`]).
    pub test_match: Vec<String>,

    /// Glob patterns for paths Jest should not consider as test files.
    ///
    /// Corresponds to the `testPathIgnorePatterns` Jest config key.
    pub test_path_ignore_patterns: Vec<String>,

    /// Config keys that were present but could not be statically extracted.
    ///
    /// Examples: a `preset` value that is a template literal, a `setupFiles`
    /// entry that is a computed expression. Recording these lets callers audit
    /// coverage gaps without silently dropping information.
    pub skipped: Vec<SkippedConfigKey>,
}

impl soll_core::annotations::OrderedPayload for JestConfig {}

const ROOT_DIR_TOKEN: &str = "<rootDir>";

impl JestConfig {
    pub fn with_root_dir(mut self, root_dir: Option<&str>) -> Self {
        let root = match root_dir {
            None => Some(".".to_owned()),
            Some(dir) if dir.starts_with('/') || dir.contains(ROOT_DIR_TOKEN) => None,
            Some(dir) => Some(format!("./{}", dir.trim_end_matches('/'))),
        };
        let Some(root) = root else {
            return self;
        };
        let mut added: Vec<ConfigFileRef> = Vec::new();
        for file_ref in &self.file_refs {
            let specifier = &file_ref.specifier;
            let resolved = if let Some(rest) = specifier.strip_prefix(ROOT_DIR_TOKEN) {
                format!("{root}{rest}")
            } else if root != "." && (specifier.starts_with("./") || specifier.starts_with("../")) {
                format!("{root}/{specifier}")
            } else {
                continue;
            };
            if !self
                .file_refs
                .iter()
                .any(|r| r.option == file_ref.option && r.specifier == resolved)
            {
                added.push(ConfigFileRef {
                    option: file_ref.option.clone(),
                    specifier: resolved,
                });
            }
        }
        self.file_refs.extend(added);
        self
    }
}

/// A single static file or package reference found in a Jest config option.
///
/// A `ConfigFileRef` pairs a config option kind (e.g. `Transform`) with the
/// specifier string found at that position. For array-valued options (e.g.
/// `setupFiles`), one `ConfigFileRef` is emitted per array element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigFileRef {
    /// Which Jest configuration option this reference came from.
    pub option: ConfigOption,

    /// The package name or file path string.
    ///
    /// For `testEnvironment`, the built-in shorthands `"node"` and `"jsdom"`
    /// are expanded to `"jest-environment-node"` and `"jest-environment-jsdom"`
    /// respectively before being stored here.
    pub specifier: String,
}

/// The Jest configuration key that a [`ConfigFileRef`] or [`SkippedConfigKey`] originated from.
///
/// Each variant corresponds to a known Jest config option that contains file or
/// package references. Representing these as an enum (rather than a raw string)
/// lets downstream code pattern-match on specific option kinds without string
/// comparisons.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigOption {
    /// `preset` — a Jest preset package (e.g. `"ts-jest"`, `"babel-jest"`).
    Preset,
    /// `globalSetup` — module run once before all test suites.
    GlobalSetup,
    /// `globalTeardown` — module run once after all test suites.
    GlobalTeardown,
    /// `setupFiles` — modules run before the test framework is installed, one per entry.
    SetupFiles,
    /// `setupFilesAfterFramework` — modules run after the test framework is installed.
    SetupFilesAfterFramework,
    /// `testEnvironment` — the environment in which tests are run.
    ///
    /// Built-in shorthands `"node"` and `"jsdom"` are mapped to their full
    /// package names before storage.
    TestEnvironment,
    /// `resolver` — custom module resolver package.
    Resolver,
    /// `testRunner` — custom test runner (e.g. `"jasmine2"`).
    TestRunner,
    /// `runner` — custom runner replacing the default test runner.
    Runner,
    /// `transform` — transformer modules, one entry per pattern-value pair.
    Transform,
    /// `snapshotResolver` — custom snapshot serialization/deserialization module.
    SnapshotResolver,
    /// `snapshotSerializers` — extra snapshot serializers, one per entry.
    SnapshotSerializers,
    /// `dependencyExtractor` — custom module for extracting dependencies.
    DependencyExtractor,
    /// `testResultsProcessor` — custom processor for test results (e.g. `"jest-junit"`).
    TestResultsProcessor,
    /// `prettierPath` — path to the prettier binary used by inline snapshots.
    PrettierPath,
}

/// A config key that could not be statically extracted.
///
/// When a known Jest config key is present but its value cannot be reduced to a
/// plain string (e.g. it is a template literal or a computed expression), the
/// key is recorded here so callers can log or audit the gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedConfigKey {
    /// The raw config key name (e.g. `"preset"`, `"setupFiles"`).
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
}
