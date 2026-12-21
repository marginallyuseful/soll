//! Predicate parsing and edge matching for structural and display filters.
//!
//! Predicates use `<field>=<value>` syntax. For structural filters, predicates
//! match against edge properties during BFS traversal. The `kind` field uses
//! the same canonical string representation as the JSON output (e.g. "Resolved",
//! "TypeOnly"), with `is_type_only` taking precedence over the stored `EdgeKind`.

use soll_graph::types::EdgeKind;

use crate::output::FilterPredicate;

/// Parses a `<field>=<value>` string into a [`FilterPredicate`].
///
/// Returns an error string if the input is missing the `=` separator,
/// or if either the field or value is empty.
pub fn parse_predicate(input: &str) -> Result<FilterPredicate, String> {
    let (field, value) = input
        .split_once('=')
        .ok_or_else(|| format!("invalid predicate '{input}': expected <field>=<value>"))?;
    if field.is_empty() {
        return Err(format!("invalid predicate '{input}': field is empty"));
    }
    if value.is_empty() {
        return Err(format!("invalid predicate '{input}': value is empty"));
    }
    Ok(FilterPredicate {
        field: field.to_string(),
        value: value.to_string(),
    })
}

/// Converts an [`EdgeKind`] and `is_type_only` flag to a canonical display string.
///
/// The `is_type_only` flag takes precedence: a resolved edge with `is_type_only: true`
/// is reported as `"TypeOnly"`.
fn edge_kind_str(kind: EdgeKind, is_type_only: bool) -> &'static str {
    if is_type_only {
        return "TypeOnly";
    }
    match kind {
        EdgeKind::Resolved => "Resolved",
        EdgeKind::Unresolved => "Unresolved",
        EdgeKind::TypeOnly => "TypeOnly",
        EdgeKind::Dynamic => "Dynamic",
        EdgeKind::SideEffect => "SideEffect",
        EdgeKind::PluginDeclaration => "PluginDeclaration",
    }
}

/// Tests whether a predicate matches the given edge properties.
///
/// Currently supports the `kind` field, which is compared against the canonical
/// edge kind string (with `is_type_only` precedence). Unknown fields never match.
pub fn predicate_matches_edge(
    predicate: &FilterPredicate,
    kind: EdgeKind,
    is_type_only: bool,
) -> bool {
    match predicate.field.as_str() {
        "kind" => edge_kind_str(kind, is_type_only) == predicate.value,
        _ => false,
    }
}
