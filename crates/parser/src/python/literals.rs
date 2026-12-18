use std::collections::HashSet;

use tree_sitter::Node;

use super::paths::{literal_path, PathEval};
use super::syntax::{named_children, text};
use super::PythonTestLiteral;

const PATH_SUFFIXES: &[&str] = &[
    ".py", ".json", ".yaml", ".yml", ".toml", ".txt", ".csv", ".cfg", ".ini",
];

const UNSUPPORTED_PREFIXES: &[char] = &['f', 'b', 't'];

pub(super) fn is_test_module(file_name: &str) -> bool {
    file_name == "conftest.py"
        || (file_name.starts_with("test_") && file_name.ends_with(".py"))
        || file_name.ends_with("_test.py")
}

pub(super) fn test_literals(
    root: Node<'_>,
    source: &str,
    imported: &HashSet<String>,
) -> Vec<PythonTestLiteral> {
    let mut found = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        let nested = match node.kind() {
            "string" => named_children(node),
            "concatenated_string" => named_children(node)
                .into_iter()
                .flat_map(named_children)
                .collect(),
            _ => named_children(node),
        };
        if matches!(node.kind(), "string" | "concatenated_string") && !is_docstring(node) {
            if let Some(value) = literal_value(node, source) {
                if names_a_module(&value, imported) || names_a_path(&value) {
                    found.push(PythonTestLiteral {
                        value,
                        start: node.start_byte() as u32,
                        end: node.end_byte() as u32,
                    });
                }
            }
        }
        pending.extend(nested.into_iter().rev());
    }
    found
}

fn literal_value(node: Node<'_>, source: &str) -> Option<String> {
    let parts = match node.kind() {
        "concatenated_string" => named_children(node),
        _ => vec![node],
    };
    parts
        .into_iter()
        .map(|part| plain_string_content(part, source))
        .collect()
}

fn plain_string_content(node: Node<'_>, source: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let children = named_children(node);
    let start = children
        .iter()
        .find(|child| child.kind() == "string_start")?;
    let end = children
        .iter()
        .rfind(|child| child.kind() == "string_end")?;
    let prefix = text(*start, source).to_ascii_lowercase();
    if prefix.contains(UNSUPPORTED_PREFIXES) {
        return None;
    }
    Some(source[start.end_byte()..end.start_byte()].to_string())
}

fn is_docstring(node: Node<'_>) -> bool {
    let Some(statement) = node
        .parent()
        .filter(|parent| parent.kind() == "expression_statement")
    else {
        return false;
    };
    let Some(container) = statement.parent() else {
        return false;
    };
    let is_body = match container.kind() {
        "module" => true,
        "block" => container.parent().is_some_and(|owner| {
            matches!(owner.kind(), "function_definition" | "class_definition")
        }),
        _ => false,
    };
    is_body && named_children(container).first() == Some(&statement)
}

fn names_a_module(value: &str, imported: &HashSet<String>) -> bool {
    let segments: Vec<&str> = value.split('.').collect();
    segments.iter().all(|segment| is_identifier(segment))
        && (segments.len() >= 2 || imported.contains(value))
}

fn is_identifier(segment: &str) -> bool {
    let mut characters = segment.chars();
    characters
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && characters.all(|character| character.is_alphanumeric() || character == '_')
}

fn names_a_path(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let looks_like_a_path =
        value.contains('/') || PATH_SUFFIXES.iter().any(|suffix| lower.ends_with(suffix));
    looks_like_a_path && matches!(literal_path(value), PathEval::Repo(_))
}
