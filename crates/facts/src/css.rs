use soll_core::{Interner, ModuleSpecifier, Span};
use soll_parser::types::ImportRecord;

pub(crate) fn is_css_path(path: &str) -> bool {
    path.ends_with(".css")
}

pub(crate) fn css_imports(source: &str, interner: &mut Interner) -> Vec<ImportRecord> {
    css_import_specifiers(source)
        .into_iter()
        .filter_map(|(specifier, span)| {
            local_specifier(&specifier).map(|local| ImportRecord {
                specifier: ModuleSpecifier(interner.intern(&local)),
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                all_specifiers_type: false,
                is_side_effect: true,
                is_dynamic: false,
                span,
            })
        })
        .collect()
}

fn local_specifier(specifier: &str) -> Option<String> {
    let has_scheme = specifier
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.is_empty() && !scheme.contains('/'));
    if specifier.is_empty() || has_scheme || specifier.starts_with('/') {
        return None;
    }
    Some(specifier.to_owned())
}

fn css_import_specifiers(source: &str) -> Vec<(String, Span)> {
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
            b'"' | b'\'' => index = string_end(bytes, index),
            b'@' if starts_with_ignore_case(&source[index + 1..], "import") => {
                let start = index;
                index += "@import".len();
                if let Some((specifier, end)) = import_target(source, index) {
                    found.push((
                        specifier,
                        Span {
                            start: start as u32,
                            end: end as u32,
                        },
                    ));
                    index = end;
                }
            }
            _ => index += 1,
        }
    }
    found
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len()
        && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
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
    let end = string_end(source.as_bytes(), open);
    let close = source.as_bytes().get(end.checked_sub(1)?)?;
    if end <= open + 1 || *close != source.as_bytes()[open] {
        return None;
    }
    Some((source[open + 1..end - 1].to_owned(), end))
}

fn import_target(source: &str, after_keyword: usize) -> Option<(String, usize)> {
    let rest = &source[after_keyword..];
    let trimmed = rest.trim_start();
    if trimmed.len() == rest.len() && !trimmed.starts_with(['"', '\'']) {
        return None;
    }
    let at = after_keyword + (rest.len() - trimmed.len());
    match trimmed.as_bytes().first()? {
        b'"' | b'\'' => quoted(source, at),
        _ if starts_with_ignore_case(trimmed, "url(") => {
            let inner = at + "url(".len();
            let inner_text = &source[inner..];
            let value_at = inner + (inner_text.len() - inner_text.trim_start().len());
            let (value, value_end) = match source.as_bytes().get(value_at)? {
                b'"' | b'\'' => quoted(source, value_at)?,
                _ => {
                    let close = source[value_at..].find(')')?;
                    (
                        source[value_at..value_at + close].trim_end().to_owned(),
                        value_at + close,
                    )
                }
            };
            let close = source[value_end..].find(')')?;
            Some((value, value_end + close + 1))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specifiers(source: &str) -> Vec<String> {
        css_import_specifiers(source)
            .into_iter()
            .filter_map(|(specifier, _)| local_specifier(&specifier))
            .collect()
    }

    #[test]
    fn css_import_forms_give_local_specifiers() {
        let source = "@charset \"utf-8\";\n\
            /* @import \"commented.css\"; */\n\
            @import \"./a.css\";\n\
            @import 'b.css' layer(base);\n\
            @IMPORT url(c.css) print;\n\
            @import url( \"../d.css\" ) supports(display: grid);\n\
            @import url('e.css');\n\
            @import\"f.css\";\n\
            @import \"https://example.invalid/g.css\";\n\
            @import url(data:text/css,body{});\n\
            @import \"/h.css\";\n\
            @important-rule {}\n\
            .x::before { content: \"@import 'i.css'\"; }\n";
        assert_eq!(
            specifiers(source),
            ["./a.css", "b.css", "c.css", "../d.css", "e.css", "f.css"]
        );
    }
}
