//! JSON Jest config parser (`jest.config.json`).
//!
//! This module implements extraction from a pre-parsed `serde_json::Value`.
//! The caller is responsible for reading and JSON-parsing the file; this module
//! only performs the key-by-key extraction.
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Dynamic values (computed expressions, template literals) are recorded as
//! [`SkippedConfigKey`] entries rather than silently dropped.

use serde_json::Value;
use soll_core::json::entries_in_specified_file_order;

use crate::types::{
    ConfigFileRef, ConfigOption, JestConfig, SkipReason, SkippedConfigKey, DEFAULT_TEST_MATCH,
};

/// Extract Jest configuration metadata from a pre-parsed JSON value.
///
/// `value` should be the top-level `serde_json::Value` of a `jest.config.json`
/// file. Non-object values (arrays, strings, etc.) are treated as empty configs.
///
/// # Behaviour
///
/// - Known string keys (e.g. `preset`, `testEnvironment`) produce a single
///   [`ConfigFileRef`].
/// - Known array-of-strings keys (e.g. `setupFiles`) produce one
///   [`ConfigFileRef`] per element.
/// - `transform` values may be a string or a `[module, options]` tuple; only
///   the module string is extracted.
/// - `testMatch` defaults to [`DEFAULT_TEST_MATCH`] when absent.
/// - Unknown keys are silently ignored; this is not an error because Jest
///   configs can contain project-specific options.
pub fn parse_json(value: &Value) -> JestConfig {
    let obj = match value.as_object() {
        Some(o) => o,
        None => {
            return JestConfig {
                file_refs: vec![],
                test_match: default_test_match(),
                test_path_ignore_patterns: vec![],
                skipped: vec![],
            }
        }
    };

    let mut file_refs: Vec<ConfigFileRef> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();

    // ── single-string keys ────────────────────────────────────────────────────

    extract_string_key(obj, "preset", ConfigOption::Preset, &mut file_refs);
    extract_string_key(
        obj,
        "globalSetup",
        ConfigOption::GlobalSetup,
        &mut file_refs,
    );
    extract_string_key(
        obj,
        "globalTeardown",
        ConfigOption::GlobalTeardown,
        &mut file_refs,
    );
    extract_string_key(obj, "resolver", ConfigOption::Resolver, &mut file_refs);
    extract_string_key(obj, "testRunner", ConfigOption::TestRunner, &mut file_refs);
    extract_string_key(obj, "runner", ConfigOption::Runner, &mut file_refs);
    extract_string_key(
        obj,
        "snapshotResolver",
        ConfigOption::SnapshotResolver,
        &mut file_refs,
    );
    extract_string_key(
        obj,
        "dependencyExtractor",
        ConfigOption::DependencyExtractor,
        &mut file_refs,
    );
    extract_string_key(
        obj,
        "testResultsProcessor",
        ConfigOption::TestResultsProcessor,
        &mut file_refs,
    );
    extract_string_key(
        obj,
        "prettierPath",
        ConfigOption::PrettierPath,
        &mut file_refs,
    );

    // ── testEnvironment (string, with built-in shorthand mapping) ─────────────

    if let Some(v) = obj.get("testEnvironment") {
        if let Some(s) = v.as_str() {
            let specifier = map_test_environment(s);
            file_refs.push(ConfigFileRef {
                option: ConfigOption::TestEnvironment,
                specifier: specifier.to_string(),
            });
        }
    }

    // ── array-of-strings keys ─────────────────────────────────────────────────

    extract_string_array_key(obj, "setupFiles", ConfigOption::SetupFiles, &mut file_refs);
    extract_string_array_key(
        obj,
        "setupFilesAfterFramework",
        ConfigOption::SetupFilesAfterFramework,
        &mut file_refs,
    );
    extract_string_array_key(
        obj,
        "setupFilesAfterEnv",
        ConfigOption::SetupFilesAfterFramework,
        &mut file_refs,
    );
    extract_string_array_key(
        obj,
        "snapshotSerializers",
        ConfigOption::SnapshotSerializers,
        &mut file_refs,
    );

    // ── transform (object: pattern → string | [string, options]) ─────────────

    if let Some(v) = obj.get("transform") {
        extract_transform(v, &mut file_refs, &mut skipped);
    }

    // ── testMatch ─────────────────────────────────────────────────────────────

    let test_match = match obj.get("testMatch") {
        Some(v) => extract_string_array(v),
        None => default_test_match(),
    };

    // ── testPathIgnorePatterns ────────────────────────────────────────────────

    let test_path_ignore_patterns = match obj.get("testPathIgnorePatterns") {
        Some(v) => extract_string_array(v),
        None => vec![],
    };

    JestConfig {
        file_refs,
        test_match,
        test_path_ignore_patterns,
        skipped,
    }
    .with_root_dir(obj.get("rootDir").and_then(Value::as_str))
}

// ── private helpers ───────────────────────────────────────────────────────────

/// Map Jest's built-in `testEnvironment` shorthands to their full package names.
///
/// Jest interprets `"node"` as `jest-environment-node` and `"jsdom"` as
/// `jest-environment-jsdom`. Any other value is returned unchanged.
fn map_test_environment(s: &str) -> &str {
    match s {
        "node" => "jest-environment-node",
        "jsdom" => "jest-environment-jsdom",
        other => other,
    }
}

/// Extract a single-string valued key into a [`ConfigFileRef`].
///
/// If the key is absent or not a string, the call is a no-op.
fn extract_string_key(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
) {
    if let Some(v) = obj.get(key) {
        if let Some(s) = v.as_str() {
            out.push(ConfigFileRef {
                option,
                specifier: s.to_string(),
            });
        }
    }
}

/// Extract an array-of-strings valued key, pushing one [`ConfigFileRef`] per element.
///
/// Non-string elements within the array are skipped silently (JSON configs
/// cannot contain computed values, so this only happens on malformed configs).
fn extract_string_array_key(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
) {
    if let Some(v) = obj.get(key) {
        if let Some(arr) = v.as_array() {
            for elem in arr {
                if let Some(s) = elem.as_str() {
                    out.push(ConfigFileRef {
                        option: option.clone(),
                        specifier: s.to_string(),
                    });
                }
            }
        }
    }
}

/// Extract all string values from a JSON array, ignoring non-string elements.
///
/// Used for `testMatch` and `testPathIgnorePatterns`.
fn extract_string_array(v: &Value) -> Vec<String> {
    match v.as_array() {
        Some(arr) => arr
            .iter()
            .filter_map(|elem| elem.as_str().map(str::to_string))
            .collect(),
        None => vec![],
    }
}

/// Extract transformer module specifiers from a Jest `transform` object.
///
/// Each value in the transform object is either:
/// - A string: the module specifier directly.
/// - An array: `[module_specifier, options]` — only the first element is used.
///
/// Non-conforming values (e.g. objects) are recorded as skipped with
/// [`SkipReason::ComputedValue`].
fn extract_transform(v: &Value, out: &mut Vec<ConfigFileRef>, skipped: &mut Vec<SkippedConfigKey>) {
    let obj = match v.as_object() {
        Some(o) => o,
        None => return,
    };

    for (_pattern, transformer) in entries_in_specified_file_order(obj) {
        match transformer {
            Value::String(s) => {
                out.push(ConfigFileRef {
                    option: ConfigOption::Transform,
                    specifier: s.clone(),
                });
            }
            Value::Array(arr) => {
                // Expect [module_string, options]; take the first element.
                match arr.first() {
                    Some(Value::String(s)) => {
                        out.push(ConfigFileRef {
                            option: ConfigOption::Transform,
                            specifier: s.clone(),
                        });
                    }
                    _ => {
                        skipped.push(SkippedConfigKey {
                            option: "transform".to_string(),
                            reason: SkipReason::ComputedValue,
                        });
                    }
                }
            }
            _ => {
                skipped.push(SkippedConfigKey {
                    option: "transform".to_string(),
                    reason: SkipReason::ComputedValue,
                });
            }
        }
    }
}

/// Return Jest's default `testMatch` globs as owned strings.
fn default_test_match() -> Vec<String> {
    DEFAULT_TEST_MATCH.iter().map(|s| s.to_string()).collect()
}
