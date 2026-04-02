//! Integration tests for the CLI JSON output envelope types.
//!
//! These tests verify that `CliResponse`, `CliError`, and `Timing` serialise
//! correctly to the camelCase JSON envelope defined in the tech-strategy spec.

use filescope_cli::output::{CliError, CliResponse, Timing};

/// Verifies that `CliResponse::ok` serialises with `ok: true`, the provided
/// data, errors, and timing fields present in the JSON output.
#[test]
fn cli_output_ok_response_serialises_correctly() {
    let timing = Timing {
        total_ms: 42,
        parse_ms: 10,
        resolve_ms: 15,
        graph_ms: 17,
    };
    let errors = vec![CliError {
        code: "W001".to_string(),
        message: "soft warning".to_string(),
        file: None,
        line: None,
        column: None,
        help: None,
    }];
    let response = CliResponse::ok(vec!["src/a.ts".to_string()], errors, timing);
    let value = serde_json::to_value(&response).expect("serialisation must succeed");

    assert_eq!(value["ok"], true);
    assert_eq!(value["data"][0], "src/a.ts");
    assert_eq!(value["errors"][0]["code"], "W001");
    assert_eq!(value["timing"]["totalMs"], 42);
    assert_eq!(value["timing"]["parseMs"], 10);
    assert_eq!(value["timing"]["resolveMs"], 15);
    assert_eq!(value["timing"]["graphMs"], 17);
}

/// Verifies that `CliResponse::err` serialises with `ok: false` and
/// `data: null` so consumers can distinguish hard failures from successes.
#[test]
fn cli_output_err_response_has_ok_false_and_null_data() {
    let errors = vec![CliError {
        code: "E001".to_string(),
        message: "hard failure".to_string(),
        file: Some("src/bad.ts".to_string()),
        line: Some(10),
        column: Some(5),
        help: Some("check imports".to_string()),
    }];
    let response: CliResponse<Vec<String>> = CliResponse::err(errors);
    let value = serde_json::to_value(&response).expect("serialisation must succeed");

    assert_eq!(value["ok"], false);
    assert!(value["data"].is_null(), "data must be null on hard failure");
    assert_eq!(value["errors"][0]["code"], "E001");
    assert_eq!(value["errors"][0]["message"], "hard failure");
}

/// Verifies that optional `CliError` fields are omitted from the JSON when
/// set to `None`, keeping the wire format compact for the common case.
#[test]
fn cli_output_cli_error_optional_fields_omitted_when_none() {
    let error = CliError {
        code: "W002".to_string(),
        message: "no location info".to_string(),
        file: None,
        line: None,
        column: None,
        help: None,
    };
    let value = serde_json::to_value(&error).expect("serialisation must succeed");

    // Required fields must be present.
    assert!(value.get("code").is_some());
    assert!(value.get("message").is_some());

    // Optional fields must be absent (not `null`) when None.
    assert!(value.get("file").is_none(), "file must be absent when None");
    assert!(value.get("line").is_none(), "line must be absent when None");
    assert!(
        value.get("column").is_none(),
        "column must be absent when None"
    );
    assert!(value.get("help").is_none(), "help must be absent when None");
}

/// Verifies that `CliError` optional fields are present in the JSON when
/// set to `Some`, so callers receive full diagnostic information.
#[test]
fn cli_output_cli_error_optional_fields_present_when_some() {
    let error = CliError {
        code: "E002".to_string(),
        message: "located error".to_string(),
        file: Some("src/lib.rs".to_string()),
        line: Some(42),
        column: Some(8),
        help: Some("add extern crate".to_string()),
    };
    let value = serde_json::to_value(&error).expect("serialisation must succeed");

    assert_eq!(value["file"], "src/lib.rs");
    assert_eq!(value["line"], 42);
    assert_eq!(value["column"], 8);
    assert_eq!(value["help"], "add extern crate");
}

/// Verifies that `Timing::default()` produces all-zero fields, which is the
/// correct initial state before any profiling measurements are recorded.
#[test]
fn cli_output_timing_default_produces_all_zeros() {
    let timing = Timing::default();
    assert_eq!(timing.total_ms, 0);
    assert_eq!(timing.parse_ms, 0);
    assert_eq!(timing.resolve_ms, 0);
    assert_eq!(timing.graph_ms, 0);
}

/// Verifies that `Timing` serialises to camelCase keys as required by the
/// JSON envelope spec, so JavaScript consumers receive idiomatic field names.
#[test]
fn cli_output_timing_serialises_to_camel_case() {
    let timing = Timing {
        total_ms: 100,
        parse_ms: 20,
        resolve_ms: 30,
        graph_ms: 50,
    };
    let value = serde_json::to_value(&timing).expect("serialisation must succeed");

    assert!(value.get("totalMs").is_some(), "totalMs must be camelCase");
    assert!(value.get("parseMs").is_some(), "parseMs must be camelCase");
    assert!(
        value.get("resolveMs").is_some(),
        "resolveMs must be camelCase"
    );
    assert!(value.get("graphMs").is_some(), "graphMs must be camelCase");

    // Snake_case variants must be absent.
    assert!(value.get("total_ms").is_none());
    assert!(value.get("parse_ms").is_none());
    assert!(value.get("resolve_ms").is_none());
    assert!(value.get("graph_ms").is_none());
}

/// Verifies that the full JSON envelope structure matches the tech-strategy
/// spec: `{ ok, data, errors, timing }` with camelCase keys throughout.
#[test]
fn cli_output_full_envelope_structure_matches_spec() {
    let timing = Timing::default();
    let response = CliResponse::ok(serde_json::json!({"files": ["a.ts"]}), vec![], timing);
    let value = serde_json::to_value(&response).expect("serialisation must succeed");

    // All top-level envelope keys must be present.
    assert!(value.get("ok").is_some(), "ok must be present");
    assert!(value.get("data").is_some(), "data must be present");
    assert!(value.get("errors").is_some(), "errors must be present");
    assert!(value.get("timing").is_some(), "timing must be present");

    // No snake_case variants.
    assert!(value.get("ok").is_some());
    let timing_val = &value["timing"];
    assert!(timing_val.get("totalMs").is_some());
}
