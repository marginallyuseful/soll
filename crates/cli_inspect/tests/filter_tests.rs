//! Tests for predicate parsing and edge matching.

use soll_cli_inspect::filter::{parse_predicate, predicate_matches_edge};
use soll_cli_inspect::output::FilterPredicate;
use soll_graph::types::EdgeKind;

#[test]
fn parse_predicate_splits_on_equals() {
    let pred = parse_predicate("kind=TypeOnly").expect("must parse");
    assert_eq!(pred.field, "kind");
    assert_eq!(pred.value, "TypeOnly");
}

#[test]
fn parse_predicate_rejects_missing_equals() {
    let result = parse_predicate("kindTypeOnly");
    assert!(result.is_err());
}

#[test]
fn parse_predicate_rejects_empty_field() {
    let result = parse_predicate("=TypeOnly");
    assert!(result.is_err());
}

#[test]
fn parse_predicate_rejects_empty_value() {
    let result = parse_predicate("kind=");
    assert!(result.is_err());
}

#[test]
fn predicate_matches_edge_kind_resolved() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "Resolved".to_string(),
    };
    assert!(predicate_matches_edge(&pred, EdgeKind::Resolved, false));
    assert!(!predicate_matches_edge(&pred, EdgeKind::TypeOnly, false));
}

#[test]
fn predicate_matches_edge_kind_type_only_via_flag() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "TypeOnly".to_string(),
    };
    // is_type_only flag overrides EdgeKind::Resolved to "TypeOnly"
    assert!(predicate_matches_edge(&pred, EdgeKind::Resolved, true));
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}

#[test]
fn predicate_matches_edge_kind_side_effect() {
    let pred = FilterPredicate {
        field: "kind".to_string(),
        value: "SideEffect".to_string(),
    };
    assert!(predicate_matches_edge(&pred, EdgeKind::SideEffect, false));
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}

#[test]
fn predicate_with_unknown_field_never_matches() {
    let pred = FilterPredicate {
        field: "unknown".to_string(),
        value: "foo".to_string(),
    };
    assert!(!predicate_matches_edge(&pred, EdgeKind::Resolved, false));
}
