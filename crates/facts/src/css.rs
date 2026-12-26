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
    let path = specifier
        .split_once('?')
        .map_or(specifier, |(path, _query)| path);
    (!path.is_empty()).then(|| path.to_owned())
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
            b'u' | b'U' if opens_unquoted_url(source, index) => {
                index = source[index..]
                    .find(')')
                    .map_or(bytes.len(), |close| index + close + 1);
            }
            b'@' if read_identifier(source, index + 1)
                .0
                .eq_ignore_ascii_case("import") =>
            {
                let start = index;
                index = read_identifier(source, index + 1).1;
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

fn opens_unquoted_url(source: &str, index: usize) -> bool {
    let after_identifier_character = index > 0
        && matches!(source.as_bytes()[index - 1], b'-' | b'_' | b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9');
    if after_identifier_character || !starts_with_ignore_case(&source[index..], "url(") {
        return false;
    }
    let inner = &source[index + "url(".len()..];
    !inner.trim_start().starts_with(['"', '\''])
}

fn read_identifier(source: &str, start: usize) -> (String, usize) {
    let mut name = String::new();
    let mut index = start;
    while let Some(character) = source[index..].chars().next() {
        if character == '\\' {
            let (decoded, length) = read_escape(&source[index + 1..]);
            let Some(decoded) = decoded else { break };
            name.push(decoded);
            index += 1 + length;
        } else if character.is_ascii_alphanumeric()
            || character == '-'
            || character == '_'
            || !character.is_ascii()
        {
            name.push(character);
            index += character.len_utf8();
        } else {
            break;
        }
    }
    (name, index)
}

fn read_escape(after_backslash: &str) -> (Option<char>, usize) {
    let Some(first) = after_backslash.chars().next() else {
        return (None, 0);
    };
    if first == '\n' {
        return (None, 0);
    }
    if !first.is_ascii_hexdigit() {
        return (Some(first), first.len_utf8());
    }
    let digits = after_backslash
        .bytes()
        .take(6)
        .take_while(u8::is_ascii_hexdigit)
        .count();
    let code = u32::from_str_radix(&after_backslash[..digits], 16).unwrap_or(0);
    let decoded = char::from_u32(code)
        .filter(|character| *character != '\0')
        .unwrap_or('\u{FFFD}');
    let whitespace = after_backslash[digits..]
        .chars()
        .next()
        .filter(char::is_ascii_whitespace)
        .map_or(0, char::len_utf8);
    (Some(decoded), digits + whitespace)
}

fn unescape(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut index = 0;
    while let Some(character) = text[index..].chars().next() {
        if character == '\\' {
            let (escaped, length) = read_escape(&text[index + 1..]);
            decoded.extend(escaped);
            let skipped = if length == 0 {
                text[index + 1..].chars().next().map_or(0, char::len_utf8)
            } else {
                length
            };
            index += 1 + skipped;
        } else {
            decoded.push(character);
            index += character.len_utf8();
        }
    }
    decoded
}

fn skip_trivia(source: &str, start: usize) -> usize {
    let mut index = start;
    loop {
        let rest = &source[index..];
        let trimmed = rest.trim_start();
        index += rest.len() - trimmed.len();
        if let Some(comment) = trimmed.strip_prefix("/*") {
            index += 2 + comment.find("*/").map_or(comment.len(), |end| end + 2);
        } else {
            return index;
        }
    }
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
    Some((unescape(&source[open + 1..end - 1]), end))
}

fn import_target(source: &str, after_keyword: usize) -> Option<(String, usize)> {
    let at = skip_trivia(source, after_keyword);
    let rest = &source[at..];
    if at == after_keyword && !rest.starts_with(['"', '\'']) {
        return None;
    }
    match rest.as_bytes().first()? {
        b'"' | b'\'' => quoted(source, at),
        _ if starts_with_ignore_case(rest, "url(") => {
            let inner = at + "url(".len();
            let inner_text = &source[inner..];
            let value_at = inner + (inner_text.len() - inner_text.trim_start().len());
            let (value, value_end) = match source.as_bytes().get(value_at)? {
                b'"' | b'\'' => quoted(source, value_at)?,
                _ => {
                    let close = source[value_at..].find(')')?;
                    (
                        unescape(source[value_at..value_at + close].trim_end()),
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

    #[test]
    fn css_import_forms_with_comments_escapes_and_queries_give_local_specifiers() {
        let source = "@import /* a */ \"a.css\";\n\
            @import/* b */url( b.css );\n\
            @import \"\\63 .css\";\n\
            @\\69mport 'd.css';\n\
            @import \"e.css?v=1\";\n\
            @import url(f\\.css);\n";
        assert_eq!(
            specifiers(source),
            ["a.css", "b.css", "c.css", "d.css", "e.css", "f.css"]
        );
    }

    #[test]
    fn css_import_after_an_unquoted_url_with_a_comment_opener_is_found() {
        let source = ".a { background: url(a/*.png) }\n\
            .b { background: URL( 'q/*.png' ) }\n\
            @import \"g.css\";\n";
        assert_eq!(specifiers(source), ["g.css"]);
    }
}
