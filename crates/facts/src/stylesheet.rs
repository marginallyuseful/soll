//! Scanner for the files that a Sass or Less stylesheet loads.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::{AnnotationKey, FileCategory, FileId, RootRelativePath, TypeTag, Vfs};

use crate::types::{ContentHash, FileFact};

/// Annotation key of the load specifiers of a `.scss` or `.less` file, in source order.
pub const STYLESHEET_LOADS: AnnotationKey<Vec<String>> =
    AnnotationKey::new("stylesheet.loads", TypeTag::VecString);

/// The dialect of a stylesheet that has load rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    /// Sass syntax with braces (`.scss`).
    Scss,
    /// Less syntax (`.less`).
    Less,
}

impl Dialect {
    /// Returns the dialect of a root-relative path, or `None` for any other file.
    pub fn of_path(path: &str) -> Option<Self> {
        match path.rsplit_once('.')?.1 {
            "scss" => Some(Self::Scss),
            "less" => Some(Self::Less),
            _ => None,
        }
    }
}

/// Returns the specifiers that `@use`, `@forward` and `@import` rules name and that the compiler loads from a file.
///
/// A plain CSS import, a URL, a Sass built-in module and a specifier with interpolation load no file.
pub fn stylesheet_loads(source: &str, dialect: Dialect) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = source[index + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| index + 2 + end + 2);
            }
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index = source[index..]
                    .find('\n')
                    .map_or(bytes.len(), |end| index + end);
            }
            b'"' | b'\'' => index = string_end(bytes, index),
            b'@' => {
                let (rule, end) = rule_name(source, index + 1);
                index = end;
                match (rule, dialect) {
                    ("use" | "forward", Dialect::Scss) => {
                        let (specifier, end) = first_string(source, index);
                        index = end;
                        found.extend(specifier.filter(|text| loads_a_file(text, false)));
                    }
                    ("import", _) => {
                        let (specifiers, options, end) = import_list(source, index, dialect);
                        index = end;
                        let as_css = options.split(',').any(|option| option.trim() == "css");
                        let as_less = options.split(',').any(|option| option.trim() == "less");
                        found.extend(
                            specifiers
                                .into_iter()
                                .filter(|text| !as_css && loads_a_file(text, as_less)),
                        );
                    }
                    _ => {}
                }
            }
            _ => index += 1,
        }
    }
    found
}

pub(crate) fn extract_stylesheet_file(
    path: &Path,
    rel_path: RootRelativePath,
    category: FileCategory,
    file_id: FileId,
    vfs: &dyn Vfs,
) -> Option<FileFact> {
    let dialect = Dialect::of_path(rel_path.as_str())?;
    let content = vfs.read_to_string(path).ok()?;
    let loads = stylesheet_loads(&content, dialect);
    if loads.is_empty() {
        return None;
    }
    let mut annotations = Annotations::new();
    annotations.set(&STYLESHEET_LOADS, &loads);
    Some(FileFact {
        file_id,
        path: rel_path,
        category,
        content_hash: ContentHash::from_bytes(content.as_bytes()),
        parsed: soll_parser::types::ParsedFile {
            file_id,
            imports: Vec::new(),
            exports: Vec::new(),
            annotations: Annotations::new(),
        },
        annotations,
    })
}

fn rule_name(source: &str, start: usize) -> (&str, usize) {
    let length = source[start..]
        .find(|character: char| !character.is_ascii_alphabetic() && character != '-')
        .unwrap_or(source.len() - start);
    (&source[start..start + length], start + length)
}

fn string_end(bytes: &[u8], open: usize) -> usize {
    let quote = bytes[open];
    let mut index = open + 1;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' => index += 2,
            byte if byte == quote || byte == b'\n' => return index + 1,
            _ => index += 1,
        }
    }
    bytes.len()
}

fn quoted(source: &str, open: usize) -> Option<(String, usize)> {
    let bytes = source.as_bytes();
    let end = string_end(bytes, open);
    (end > open + 1 && bytes.get(end - 1) == Some(&bytes[open]))
        .then(|| (source[open + 1..end - 1].to_owned(), end))
}

fn skip_space(source: &str, from: usize) -> usize {
    from + source[from..].len() - source[from..].trim_start().len()
}

fn first_string(source: &str, from: usize) -> (Option<String>, usize) {
    let at = skip_space(source, from);
    match source.as_bytes().get(at) {
        Some(b'"' | b'\'') => match quoted(source, at) {
            Some((text, end)) => (Some(text), end),
            None => (None, at + 1),
        },
        _ => (None, at),
    }
}

fn import_list(source: &str, from: usize, dialect: Dialect) -> (Vec<String>, String, usize) {
    let mut specifiers = Vec::new();
    let mut options = String::new();
    let mut at = skip_space(source, from);
    if dialect == Dialect::Less && source.as_bytes().get(at) == Some(&b'(') {
        let close = source[at..]
            .find(')')
            .map_or(source.len(), |close| at + close);
        options = source[at + 1..close.max(at + 1)].to_owned();
        at = (close + 1).min(source.len());
    }
    loop {
        at = skip_space(source, at);
        let (specifier, end) = import_item(source, at);
        let Some(specifier) = specifier else {
            return (specifiers, options, end.max(at));
        };
        specifiers.push(specifier);
        at = skip_space(source, end);
        if dialect == Dialect::Scss && source.as_bytes().get(at) == Some(&b',') {
            at += 1;
        } else {
            return (specifiers, options, at);
        }
    }
}

fn import_item(source: &str, at: usize) -> (Option<String>, usize) {
    let rest = &source[at..];
    match rest.as_bytes().first() {
        Some(b'"' | b'\'') => match quoted(source, at) {
            Some((text, end)) => (Some(text), end),
            None => (None, at + 1),
        },
        _ if rest.len() >= 4 && rest.as_bytes()[..4].eq_ignore_ascii_case(b"url(") => {
            let inner = skip_space(source, at + 4);
            match source.as_bytes().get(inner) {
                Some(b'"' | b'\'') => match quoted(source, inner) {
                    Some((text, end)) => (
                        Some(text),
                        source[end..].find(')').map_or(end, |close| end + close + 1),
                    ),
                    None => (None, inner),
                },
                _ => (
                    None,
                    source[inner..]
                        .find(')')
                        .map_or(inner, |close| inner + close + 1),
                ),
            }
        }
        _ => (None, at),
    }
}

fn loads_a_file(specifier: &str, as_less: bool) -> bool {
    let has_scheme = specifier
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains('/'));
    let plain_css = (specifier.ends_with(".css") && !as_less) || specifier.starts_with("//");
    let interpolated = specifier.contains("#{") || specifier.contains("@{");
    !(specifier.is_empty() || has_scheme || plain_css || interpolated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scss_rules_give_the_specifiers_of_loaded_files() {
        let source = "@use \"theme\";\n\
            @use 'sass:math';\n\
            @use \"./colors\" as c with ($a: 1);\n\
            @forward \"tokens\" show $x;\n\
            @import \"one\", './two';\n\
            @import 'plain.css';\n\
            @import url(plain);\n\
            @import \"https://example.invalid/a.scss\";\n\
            @import \"dir/#{$name}\";\n\
            // @use \"line-comment\";\n\
            /* @use \"block-comment\"; */\n\
            .a::before { content: \"@use 'in-string'\"; }\n\
            @use \"last\"\n";
        assert_eq!(
            stylesheet_loads(source, Dialect::Scss),
            ["theme", "./colors", "tokens", "one", "./two", "last"]
        );
    }

    #[test]
    fn less_rules_give_the_specifiers_of_loaded_files() {
        let source = "@import \"vars\";\n\
            @import (reference) \"./mixins.less\";\n\
            @import (css, optional) url(\"plain.css\");\n\
            @import (less) \"theme.css\";\n\
            @import url(\"urlform.less\");\n\
            @import \"@{themes}/dark\";\n\
            @use \"not-less\";\n";
        assert_eq!(
            stylesheet_loads(source, Dialect::Less),
            ["vars", "./mixins.less", "theme.css", "urlform.less"]
        );
    }
}
