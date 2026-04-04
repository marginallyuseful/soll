//! Tests for the `FactsCacheTiming` output type and its integration with `Timing`.
//!
//! These tests verify serialization shape and the `skip_serializing_if` behavior
//! that omits `factsCache` from the JSON envelope when caching is disabled.

use filescope_cli::output::{FactsCacheTiming, Timing};

/// Verifies that `FactsCacheTiming` serializes to the expected camelCase JSON
/// shape with all six fields present.
#[test]
fn cache_output_facts_cache_timing_serializes_to_expected_shape() {
    let timing = FactsCacheTiming {
        tier1_hits: 100,
        tier2_hits: 50,
        misses: 10,
        hit_rate: 0.9375,
        read_us: 500,
        write_us: 200,
    };

    let value = serde_json::to_value(&timing).expect("serialization must succeed");

    assert_eq!(value["tier1Hits"], 100);
    assert_eq!(value["tier2Hits"], 50);
    assert_eq!(value["misses"], 10);
    assert!(
        (value["hitRate"].as_f64().unwrap() - 0.9375).abs() < f64::EPSILON,
        "hitRate must be 0.9375"
    );
    assert_eq!(value["readUs"], 500);
    assert_eq!(value["writeUs"], 200);

    // Verify no snake_case keys leaked through.
    assert!(value.get("tier1_hits").is_none());
    assert!(value.get("tier2_hits").is_none());
    assert!(value.get("hit_rate").is_none());
    assert!(value.get("read_us").is_none());
    assert!(value.get("write_us").is_none());
}

/// Verifies that `Timing` with `facts_cache = None` omits the `factsCache`
/// field entirely from the serialized JSON (not present as `null`).
#[test]
fn cache_output_timing_without_facts_cache_omits_field() {
    let timing = Timing {
        total_ms: 42,
        facts_cache: None,
        ..Timing::default()
    };

    let value = serde_json::to_value(&timing).expect("serialization must succeed");

    assert!(
        value.get("factsCache").is_none(),
        "factsCache must be absent when None, not null"
    );
}

/// Verifies that `Timing` with `facts_cache = Some(...)` includes the
/// `factsCache` field in the serialized JSON with the correct nested shape.
#[test]
fn cache_output_timing_with_facts_cache_includes_field() {
    let timing = Timing {
        total_ms: 100,
        facts_cache: Some(FactsCacheTiming {
            tier1_hits: 80,
            tier2_hits: 15,
            misses: 5,
            hit_rate: 0.95,
            read_us: 300,
            write_us: 100,
        }),
        ..Timing::default()
    };

    let value = serde_json::to_value(&timing).expect("serialization must succeed");

    let fc = value
        .get("factsCache")
        .expect("factsCache must be present when Some");
    assert_eq!(fc["tier1Hits"], 80);
    assert_eq!(fc["tier2Hits"], 15);
    assert_eq!(fc["misses"], 5);
    assert_eq!(fc["readUs"], 300);
    assert_eq!(fc["writeUs"], 100);
}

/// Verifies that `FactsCacheTiming::default()` produces all-zero fields,
/// matching the expected initial state before any cache operations.
#[test]
fn cache_output_facts_cache_timing_default_is_all_zeros() {
    let timing = FactsCacheTiming::default();

    assert_eq!(timing.tier1_hits, 0);
    assert_eq!(timing.tier2_hits, 0);
    assert_eq!(timing.misses, 0);
    assert!((timing.hit_rate - 0.0).abs() < f64::EPSILON);
    assert_eq!(timing.read_us, 0);
    assert_eq!(timing.write_us, 0);
}
