//! Tests for the nextest filter composition logic.
//!
//! Validates that [`compose_nextest_filter`] correctly joins fragments,
//! deduplicates whole-package filters, and handles exclude lists.

use nextest_soll::{compose_nextest_filter, FilterFragment, RunDecision};

/// Helper to create a [`FilterFragment`] from package name and filter string.
fn frag(package: &str, filter: &str) -> FilterFragment {
    FilterFragment {
        package: package.to_owned(),
        filter: filter.to_owned(),
    }
}

#[test]
fn filter_composition_single_fragment() {
    let fragments = vec![frag(
        "soll-parser",
        "package(soll-parser) & test(/^rust::/)",
    )];
    let result = compose_nextest_filter(&fragments, &[]);
    assert_eq!(
        result,
        RunDecision::Selective("package(soll-parser) & test(/^rust::/)".to_owned())
    );
}

#[test]
fn filter_composition_multiple_fragments_joined() {
    let fragments = vec![
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
        frag("soll-graph", "package(soll-graph) & test(/^reducer::/)"),
    ];
    let result = compose_nextest_filter(&fragments, &[]);
    // Sorted alphabetically, joined with ` | `.
    assert_eq!(
        result,
        RunDecision::Selective(
            "package(soll-graph) & test(/^reducer::/) | package(soll-parser) & test(/^rust::/)"
                .to_owned()
        )
    );
}

#[test]
fn filter_composition_whole_package_dedup() {
    let fragments = vec![
        frag("soll-parser", "package(soll-parser)"),
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
        frag(
            "soll-parser",
            "package(soll-parser) & binary(integration_tests)",
        ),
    ];
    let result = compose_nextest_filter(&fragments, &[]);
    // Only the whole-package filter survives; the specific ones are dropped.
    assert_eq!(
        result,
        RunDecision::Selective("package(soll-parser)".to_owned())
    );
}

#[test]
fn filter_composition_exclude_filtering() {
    let fragments = vec![
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
        frag("soll-napi", "package(soll-napi) & test(/^binding::/)"),
    ];
    let exclude = vec!["soll-napi".to_owned()];
    let result = compose_nextest_filter(&fragments, &exclude);
    assert_eq!(
        result,
        RunDecision::Selective("package(soll-parser) & test(/^rust::/)".to_owned())
    );
}

#[test]
fn filter_composition_empty_input_skips() {
    let result = compose_nextest_filter(&[], &[]);
    assert_eq!(result, RunDecision::Skip);
}

#[test]
fn filter_composition_all_fragments_excluded_skips() {
    let fragments = vec![
        frag("soll-napi", "package(soll-napi)"),
        frag("soll-jni", "package(soll-jni) & test(/^jni::/)"),
    ];
    let exclude = vec!["soll-napi".to_owned(), "soll-jni".to_owned()];
    let result = compose_nextest_filter(&fragments, &exclude);
    assert_eq!(result, RunDecision::Skip);
}

#[test]
fn filter_composition_mixed_packages_with_dedup() {
    // soll-parser has a whole-package filter plus specific ones,
    // soll-graph only has specific ones. Only soll-parser's specific
    // ones should be dropped.
    let fragments = vec![
        frag("soll-parser", "package(soll-parser)"),
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
        frag("soll-graph", "package(soll-graph) & test(/^reducer::/)"),
    ];
    let result = compose_nextest_filter(&fragments, &[]);
    assert_eq!(
        result,
        RunDecision::Selective(
            "package(soll-graph) & test(/^reducer::/) | package(soll-parser)".to_owned()
        )
    );
}

#[test]
fn filter_composition_duplicate_fragments_deduped() {
    let fragments = vec![
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
        frag("soll-parser", "package(soll-parser) & test(/^rust::/)"),
    ];
    let result = compose_nextest_filter(&fragments, &[]);
    assert_eq!(
        result,
        RunDecision::Selective("package(soll-parser) & test(/^rust::/)".to_owned())
    );
}
