//! JSON Vitest workspace config parser (`vitest.workspace.json`).
//!
//! This module implements extraction from a pre-parsed `serde_json::Value`
//! representing a `vitest.workspace.json` file. The caller is responsible for
//! reading and JSON-parsing the file; this module only performs the structural
//! extraction.
//!
//! # Design
//!
//! All extraction is purely structural — no evaluation, no environment access.
//! Non-string, non-object array elements are recorded as [`SkippedConfigKey`]
//! entries rather than silently dropped.

use serde_json::Value;
use soll_core::json::entries_in_specified_file_order;

use crate::types::{
    AliasEntry, ConfigFileRef, ConfigOption, SkipReason, SkippedConfigKey, VitestConfig,
    VitestWorkspace, DEFAULT_EXCLUDE, DEFAULT_INCLUDE,
};

/// Extract Vitest workspace configuration metadata from a pre-parsed JSON value.
///
/// `value` should be the top-level `serde_json::Value` of a
/// `vitest.workspace.json` file. The JSON workspace format is an array whose
/// elements are either:
///
/// - **Strings:** glob patterns expanding to workspace project directories.
///   Added to [`VitestWorkspace::project_globs`].
/// - **Objects:** inline project configs parsed into [`VitestConfig`] entries
///   and added to [`VitestWorkspace::inline_projects`].
/// - **Anything else:** recorded as [`SkippedConfigKey`] with
///   [`SkipReason::ComputedValue`] since JSON cannot contain dynamic expressions.
///
/// Non-array top-level values (objects, strings, etc.) are treated as empty
/// workspace configs with no projects.
pub fn parse_workspace_json(value: &Value) -> VitestWorkspace {
    let arr = match value.as_array() {
        Some(a) => a,
        None => {
            return VitestWorkspace {
                project_globs: vec![],
                inline_projects: vec![],
                skipped: vec![],
            }
        }
    };

    let mut project_globs: Vec<String> = Vec::new();
    let mut inline_projects: Vec<VitestConfig> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();

    for elem in arr {
        match elem {
            Value::String(s) => {
                project_globs.push(s.clone());
            }
            Value::Object(obj) => {
                inline_projects.push(extract_config_from_json_object(obj));
            }
            _ => {
                skipped.push(SkippedConfigKey {
                    option: "workspace_entry".to_string(),
                    reason: SkipReason::ComputedValue,
                });
            }
        }
    }

    VitestWorkspace {
        project_globs,
        inline_projects,
        skipped,
    }
}

// ── private helpers ─────────────────────────────────────────────────────────

/// Extract a `VitestConfig` from a JSON object representing an inline project.
///
/// Looks for the `test` sub-object and extracts known keys (setupFiles,
/// globalSetup, include, exclude, etc.). Keys that are absent use their default
/// values (e.g. `include` falls back to [`DEFAULT_INCLUDE`]).
///
/// This mirrors the structure of the JS/TS `extract_from_object` function but
/// operates on `serde_json::Value` instead of the oxc AST.
fn extract_config_from_json_object(obj: &serde_json::Map<String, Value>) -> VitestConfig {
    let mut file_refs: Vec<ConfigFileRef> = Vec::new();
    let mut skipped: Vec<SkippedConfigKey> = Vec::new();
    let mut include: Option<Vec<String>> = None;
    let mut exclude: Option<Vec<String>> = None;
    let mut include_source: Vec<String> = Vec::new();
    let mut benchmark_include: Vec<String> = Vec::new();
    let mut benchmark_exclude: Vec<String> = Vec::new();
    let mut typecheck_include: Vec<String> = Vec::new();
    let mut typecheck_exclude: Vec<String> = Vec::new();
    let mut resolve_aliases: Vec<AliasEntry> = Vec::new();
    let mut test_aliases: Vec<AliasEntry> = Vec::new();

    if let Some(Value::Object(test_obj)) = obj.get("test") {
        extract_test_options_json(
            test_obj,
            &mut file_refs,
            &mut skipped,
            &mut include,
            &mut exclude,
            &mut include_source,
            &mut benchmark_include,
            &mut benchmark_exclude,
            &mut typecheck_include,
            &mut typecheck_exclude,
            &mut test_aliases,
        );
    }

    if let Some(Value::Object(resolve_obj)) = obj.get("resolve") {
        extract_resolve_options_json(resolve_obj, &mut resolve_aliases);
    }

    let scope_uncertain = !skipped.is_empty()
        || obj.contains_key("root")
        || obj
            .get("test")
            .and_then(Value::as_object)
            .is_some_and(|test| test.contains_key("root") || test.contains_key("dir"));
    VitestConfig {
        file_refs,
        include: include.unwrap_or_else(default_include),
        exclude: exclude.unwrap_or_else(default_exclude),
        include_source,
        benchmark_include,
        benchmark_exclude,
        typecheck_include,
        typecheck_exclude,
        resolve_aliases,
        test_aliases,
        projects: vec![],
        skipped,
        scope_uncertain,
    }
}

/// Extract test-related options from the `test` sub-object of a JSON config.
///
/// Mirrors the JS/TS `extract_test_options` function. Handles known keys:
/// `setupFiles`, `globalSetup`, `environment`, `snapshotSerializers`,
/// `reporters`, `include`, `exclude`, `includeSource`, `coverage`,
/// `typecheck`, `benchmark`, `browser`, `alias`.
#[allow(clippy::too_many_arguments)]
fn extract_test_options_json(
    obj: &serde_json::Map<String, Value>,
    file_refs: &mut Vec<ConfigFileRef>,
    skipped: &mut Vec<SkippedConfigKey>,
    include: &mut Option<Vec<String>>,
    exclude: &mut Option<Vec<String>>,
    include_source: &mut Vec<String>,
    benchmark_include: &mut Vec<String>,
    benchmark_exclude: &mut Vec<String>,
    typecheck_include: &mut Vec<String>,
    typecheck_exclude: &mut Vec<String>,
    test_aliases: &mut Vec<AliasEntry>,
) {
    // ── single-string keys ──────────────────────────────────────────────
    extract_string_key_json(obj, "globalSetup", ConfigOption::GlobalSetup, file_refs);

    // ── environment (with Vitest-specific mapping) ──────────────────────
    if let Some(Value::String(s)) = obj.get("environment") {
        if let Some(specifier) = map_environment_json(s) {
            file_refs.push(ConfigFileRef {
                option: ConfigOption::Environment,
                specifier,
            });
        }
    }

    // ── array-of-strings keys ───────────────────────────────────────────
    extract_string_array_key_json(obj, "setupFiles", ConfigOption::SetupFiles, file_refs);
    extract_string_array_key_json(
        obj,
        "snapshotSerializers",
        ConfigOption::SnapshotSerializers,
        file_refs,
    );
    extract_string_array_key_json(obj, "reporters", ConfigOption::Reporters, file_refs);

    // ── glob pattern fields ─────────────────────────────────────────────
    if let Some(v) = obj.get("include") {
        *include = Some(extract_string_array_json(v));
    }
    if let Some(v) = obj.get("exclude") {
        *exclude = Some(extract_string_array_json(v));
    }
    if let Some(v) = obj.get("includeSource") {
        *include_source = extract_string_array_json(v);
    }

    // ── nested sub-objects ──────────────────────────────────────────────
    if let Some(Value::Object(cov_obj)) = obj.get("coverage") {
        extract_coverage_options_json(cov_obj, file_refs, skipped);
    }
    if let Some(Value::Object(tc_obj)) = obj.get("typecheck") {
        extract_typecheck_options_json(
            tc_obj,
            file_refs,
            skipped,
            typecheck_include,
            typecheck_exclude,
        );
    }
    if let Some(Value::Object(bench_obj)) = obj.get("benchmark") {
        extract_benchmark_options_json(bench_obj, benchmark_include, benchmark_exclude);
    }
    if let Some(Value::Object(browser_obj)) = obj.get("browser") {
        extract_browser_options_json(browser_obj, file_refs, skipped);
    }
    if let Some(v) = obj.get("alias") {
        extract_alias_entries_json(v, test_aliases);
    }
}

/// Extract `resolve.alias` from the `resolve` sub-object in JSON.
///
/// Mirrors the JS/TS `extract_resolve_options` function.
fn extract_resolve_options_json(
    obj: &serde_json::Map<String, Value>,
    resolve_aliases: &mut Vec<AliasEntry>,
) {
    if let Some(v) = obj.get("alias") {
        extract_alias_entries_json(v, resolve_aliases);
    }
}

/// Extract alias entries from either an object or array form in JSON.
///
/// - **Object form:** `{ "@app": "./src" }` — each key becomes `find`, each
///   string value becomes `replacement`.
/// - **Array form:** `[{ "find": "@app", "replacement": "./src" }]` — each
///   element is an object with explicit `find` and `replacement` properties.
fn extract_alias_entries_json(value: &Value, aliases: &mut Vec<AliasEntry>) {
    match value {
        Value::Object(obj) => {
            for (key, val) in entries_in_specified_file_order(obj) {
                if let Some(s) = val.as_str() {
                    aliases.push(AliasEntry {
                        find: key.clone(),
                        replacement: s.to_string(),
                    });
                }
            }
        }
        Value::Array(arr) => {
            for elem in arr {
                if let Value::Object(entry_obj) = elem {
                    let find = entry_obj
                        .get("find")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    let replacement = entry_obj
                        .get("replacement")
                        .and_then(|v| v.as_str())
                        .map(str::to_string);
                    if let (Some(f), Some(r)) = (find, replacement) {
                        aliases.push(AliasEntry {
                            find: f,
                            replacement: r,
                        });
                    }
                }
            }
        }
        _ => {}
    }
}

/// Extract a single-string-valued JSON key into a [`ConfigFileRef`].
///
/// If the key is absent or not a string, the call is a no-op.
fn extract_string_key_json(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
) {
    if let Some(Value::String(s)) = obj.get(key) {
        out.push(ConfigFileRef {
            option,
            specifier: s.clone(),
        });
    }
}

/// Extract an array-of-strings JSON key, pushing one [`ConfigFileRef`] per element.
///
/// Non-string elements within the array are silently skipped (JSON configs
/// cannot contain computed values, so this only happens on malformed configs).
fn extract_string_array_key_json(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    option: ConfigOption,
    out: &mut Vec<ConfigFileRef>,
) {
    if let Some(Value::Array(arr)) = obj.get(key) {
        for elem in arr {
            if let Value::String(s) = elem {
                out.push(ConfigFileRef {
                    option: option.clone(),
                    specifier: s.clone(),
                });
            }
        }
    }
}

/// Extract all string values from a JSON array.
///
/// Used for `include`, `exclude`, and other glob-pattern fields.
fn extract_string_array_json(v: &Value) -> Vec<String> {
    match v.as_array() {
        Some(arr) => arr
            .iter()
            .filter_map(|elem| elem.as_str().map(str::to_string))
            .collect(),
        None => vec![],
    }
}

/// Extract coverage sub-options from the `test.coverage` JSON object.
///
/// Handles `provider` (single string) and `reporter` (array of strings).
fn extract_coverage_options_json(
    obj: &serde_json::Map<String, Value>,
    file_refs: &mut Vec<ConfigFileRef>,
    _skipped: &mut Vec<SkippedConfigKey>,
) {
    extract_string_key_json(obj, "provider", ConfigOption::CoverageProvider, file_refs);
    extract_string_array_key_json(obj, "reporter", ConfigOption::CoverageReporter, file_refs);
}

/// Extract typecheck sub-options from the `test.typecheck` JSON object.
///
/// Handles `include` (glob array), `exclude` (glob array), and `checker`
/// (single string).
fn extract_typecheck_options_json(
    obj: &serde_json::Map<String, Value>,
    file_refs: &mut Vec<ConfigFileRef>,
    _skipped: &mut Vec<SkippedConfigKey>,
    typecheck_include: &mut Vec<String>,
    typecheck_exclude: &mut Vec<String>,
) {
    if let Some(v) = obj.get("include") {
        *typecheck_include = extract_string_array_json(v);
    }
    if let Some(v) = obj.get("exclude") {
        *typecheck_exclude = extract_string_array_json(v);
    }
    extract_string_key_json(obj, "checker", ConfigOption::TypecheckChecker, file_refs);
}

/// Extract benchmark sub-options from the `test.benchmark` JSON object.
///
/// Handles `include` (glob array) and `exclude` (glob array).
fn extract_benchmark_options_json(
    obj: &serde_json::Map<String, Value>,
    benchmark_include: &mut Vec<String>,
    benchmark_exclude: &mut Vec<String>,
) {
    if let Some(v) = obj.get("include") {
        *benchmark_include = extract_string_array_json(v);
    }
    if let Some(v) = obj.get("exclude") {
        *benchmark_exclude = extract_string_array_json(v);
    }
}

/// Extract browser sub-options from the `test.browser` JSON object.
///
/// Handles `provider` (single string).
fn extract_browser_options_json(
    obj: &serde_json::Map<String, Value>,
    file_refs: &mut Vec<ConfigFileRef>,
    _skipped: &mut Vec<SkippedConfigKey>,
) {
    extract_string_key_json(obj, "provider", ConfigOption::BrowserProvider, file_refs);
}

/// Map Vitest's environment names to their package specifiers (JSON variant).
///
/// See the JS/TS counterpart `map_environment` in `js.rs` for the full mapping.
fn map_environment_json(s: &str) -> Option<String> {
    match s {
        "node" => None,
        "jsdom" => Some("jsdom".to_string()),
        "happy-dom" => Some("happy-dom".to_string()),
        "edge-runtime" => Some("@edge-runtime/vm".to_string()),
        other => Some(format!("vitest-environment-{other}")),
    }
}

/// Return Vitest's default `include` globs as owned strings.
fn default_include() -> Vec<String> {
    DEFAULT_INCLUDE.iter().map(|s| s.to_string()).collect()
}

fn default_exclude() -> Vec<String> {
    DEFAULT_EXCLUDE.iter().map(|s| s.to_string()).collect()
}
