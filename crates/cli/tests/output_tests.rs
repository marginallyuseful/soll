//! Integration tests for the CLI JSON output envelope types.
//!
//! These tests verify that `CliResponse`, `CliError`, and `Timing` serialise
//! correctly to the camelCase JSON envelope defined in the tech-strategy spec.

use filescope_cli::output::{CliError, CliResponse, ReducerGroupTiming, ReducerTiming, Timing};

/// Verifies that `CliResponse::ok` serialises with `ok: true`, the provided
/// data, errors, and timing fields present in the JSON output.
#[test]
fn cli_output_ok_response_serialises_correctly() {
    let timing = Timing {
        total_ms: 42,
        listing_ms: 5,
        diff_ms: 2,
        topology_ms: 3,
        facts_ms: 20,
        base_graph_ms: 2,
        specifier_reducers: ReducerGroupTiming {
            total_ms: 8,
            items: vec![ReducerTiming {
                name: "ExtensionProbe".to_string(),
                ms: 8,
            }],
        },
        graph_reducers: ReducerGroupTiming::default(),
        enrichment_reducers: ReducerGroupTiming {
            total_ms: 4,
            items: vec![ReducerTiming {
                name: "TestClassifier".to_string(),
                ms: 4,
            }],
        },
        fact_collectors: ReducerGroupTiming::default(),
        affected_ms: 0,
        ..Timing::default()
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
    assert_eq!(value["timing"]["listingMs"], 5);
    assert_eq!(value["timing"]["diffMs"], 2);
    assert_eq!(value["timing"]["topologyMs"], 3);
    assert_eq!(value["timing"]["factsMs"], 20);
    assert_eq!(value["timing"]["baseGraphMs"], 2);
    assert_eq!(value["timing"]["specifierReducers"]["totalMs"], 8);
    assert_eq!(
        value["timing"]["specifierReducers"]["items"][0]["name"],
        "ExtensionProbe"
    );
    assert_eq!(value["timing"]["specifierReducers"]["items"][0]["ms"], 8);
    assert_eq!(value["timing"]["graphReducers"]["totalMs"], 0);
    assert_eq!(value["timing"]["enrichmentReducers"]["totalMs"], 4);
    assert_eq!(value["timing"]["affectedMs"], 0);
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
    assert_eq!(timing.listing_ms, 0);
    assert_eq!(timing.diff_ms, 0);
    assert_eq!(timing.topology_ms, 0);
    assert_eq!(timing.facts_ms, 0);
    assert_eq!(timing.base_graph_ms, 0);
    assert_eq!(timing.specifier_reducers.total_ms, 0);
    assert!(timing.specifier_reducers.items.is_empty());
    assert_eq!(timing.graph_reducers.total_ms, 0);
    assert!(timing.graph_reducers.items.is_empty());
    assert_eq!(timing.enrichment_reducers.total_ms, 0);
    assert!(timing.enrichment_reducers.items.is_empty());
    assert_eq!(timing.affected_ms, 0);
}

/// Verifies that `Timing` serialises to camelCase keys as required by the
/// JSON envelope spec, so JavaScript consumers receive idiomatic field names.
#[test]
fn cli_output_timing_serialises_to_camel_case() {
    let timing = Timing {
        total_ms: 100,
        listing_ms: 10,
        diff_ms: 3,
        topology_ms: 5,
        facts_ms: 60,
        base_graph_ms: 3,
        specifier_reducers: ReducerGroupTiming {
            total_ms: 15,
            items: vec![
                ReducerTiming {
                    name: "ExtensionProbe".to_string(),
                    ms: 10,
                },
                ReducerTiming {
                    name: "Workspace".to_string(),
                    ms: 5,
                },
            ],
        },
        graph_reducers: ReducerGroupTiming::default(),
        enrichment_reducers: ReducerGroupTiming {
            total_ms: 7,
            items: vec![
                ReducerTiming {
                    name: "TestClassifier".to_string(),
                    ms: 3,
                },
                ReducerTiming {
                    name: "ContentHash".to_string(),
                    ms: 4,
                },
            ],
        },
        fact_collectors: ReducerGroupTiming::default(),
        affected_ms: 0,
        ..Timing::default()
    };
    let value = serde_json::to_value(&timing).expect("serialisation must succeed");

    assert!(value.get("totalMs").is_some(), "totalMs must be camelCase");
    assert!(
        value.get("listingMs").is_some(),
        "listingMs must be camelCase"
    );
    assert!(value.get("diffMs").is_some(), "diffMs must be camelCase");
    assert!(
        value.get("topologyMs").is_some(),
        "topologyMs must be camelCase"
    );
    assert!(value.get("factsMs").is_some(), "factsMs must be camelCase");
    assert!(
        value.get("baseGraphMs").is_some(),
        "baseGraphMs must be camelCase"
    );
    assert!(
        value.get("specifierReducers").is_some(),
        "specifierReducers must be camelCase"
    );
    assert!(
        value.get("graphReducers").is_some(),
        "graphReducers must be camelCase"
    );
    assert!(
        value.get("enrichmentReducers").is_some(),
        "enrichmentReducers must be camelCase"
    );
    assert!(
        value.get("affectedMs").is_some(),
        "affectedMs must be camelCase"
    );

    // Verify nested reducer group timing has camelCase keys.
    let spec_reducers = &value["specifierReducers"];
    assert!(spec_reducers.get("totalMs").is_some());
    assert!(spec_reducers.get("items").is_some());

    // Verify reducer timing items have correct keys.
    let first_item = &spec_reducers["items"][0];
    assert!(first_item.get("name").is_some());
    assert!(first_item.get("ms").is_some());

    // Snake_case variants must be absent.
    assert!(value.get("total_ms").is_none());
    assert!(value.get("listing_ms").is_none());
    assert!(value.get("diff_ms").is_none());
    assert!(value.get("topology_ms").is_none());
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
    assert!(timing_val.get("listingMs").is_some());
    assert!(timing_val.get("specifierReducers").is_some());
}
