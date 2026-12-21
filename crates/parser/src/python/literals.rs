use std::collections::HashSet;

use tree_sitter::Node;

use super::paths::{literal_path, PathEval};
use super::syntax::{named_children, text};
use super::PythonTestLiteral;

const UNSUPPORTED_PREFIXES: &[char] = &['b', 't'];

const MAX_SUFFIX_LENGTH: usize = 5;

pub(super) fn test_literals(root: Node<'_>, source: &str) -> Vec<PythonTestLiteral> {
    let mut found = Vec::new();
    let mut docstrings = HashSet::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        match node.kind() {
            "module" => docstrings.extend(docstring_of(node)),
            "function_definition" | "class_definition" => {
                let body = node.child_by_field_name("body");
                docstrings.extend(body.and_then(docstring_of));
            }
            _ => {}
        }
        let nested = match node.kind() {
            "concatenated_string" => named_children(node)
                .into_iter()
                .flat_map(named_children)
                .collect(),
            _ => named_children(node),
        };
        let is_literal = matches!(node.kind(), "string" | "concatenated_string");
        if is_literal && !docstrings.contains(&node.id()) {
            if let Some(value) = literal_value(node, source) {
                if is_module_name(&value) || names_a_path(&value) {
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
    let content = &source[start.end_byte()..end.start_byte()];
    let has_placeholder = children
        .iter()
        .any(|child| matches!(child.kind(), "interpolation" | "escape_interpolation"))
        || content.contains(['{', '}']);
    if prefix.contains('f') && has_placeholder {
        return None;
    }
    Some(content.to_string())
}

fn docstring_of(container: Node<'_>) -> Option<usize> {
    let statement = named_children(container)
        .into_iter()
        .next()
        .filter(|first| first.kind() == "expression_statement")?;
    let [expression] = named_children(statement).try_into().ok()?;
    matches!(expression.kind(), "string" | "concatenated_string").then(|| expression.id())
}

pub(super) fn is_module_name(value: &str) -> bool {
    value.split('.').all(is_identifier)
}

fn is_identifier(segment: &str) -> bool {
    let mut characters = segment.chars();
    characters
        .next()
        .is_some_and(|first| first.is_alphabetic() || first == '_')
        && characters.all(|character| character.is_alphanumeric() || character == '_')
}

fn names_a_path(value: &str) -> bool {
    let is_one_word = !value.is_empty() && !value.contains(char::is_whitespace);
    let looks_like_a_path = is_one_word || value.contains('/') || has_file_suffix(value);
    looks_like_a_path
        && matches!(
            literal_path(value),
            PathEval::Repo(path) if !path.is_directory_of_the_file_or_an_ancestor()
        )
}

pub(super) fn has_file_suffix(value: &str) -> bool {
    value.rsplit_once('.').is_some_and(|(_, suffix)| {
        (1..=MAX_SUFFIX_LENGTH).contains(&suffix.len())
            && suffix.bytes().all(|byte| byte.is_ascii_alphanumeric())
    })
}
