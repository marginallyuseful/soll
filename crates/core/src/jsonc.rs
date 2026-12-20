//! JSONC support for tsconfig and jsconfig files.

use std::borrow::Cow;

/// Returns true for file names that TypeScript reads as JSONC:
/// `tsconfig.json`, `tsconfig.*.json`, `jsconfig.json` and `jsconfig.*.json`.
pub fn is_jsonc_file_name(file_name: &str) -> bool {
    ["tsconfig", "jsconfig"].iter().any(|stem| {
        file_name.strip_prefix(stem).is_some_and(|rest| {
            rest == ".json" || (rest.starts_with('.') && rest.ends_with(".json"))
        })
    })
}

/// Replaces comments and trailing commas with spaces so that strict JSON
/// parsers accept the text. Newlines and string contents stay unchanged, so
/// line and column numbers in parse errors still match the source.
pub fn strip_jsonc(source: &str) -> Cow<'_, str> {
    if !source.contains('/') && !source.contains(',') {
        return Cow::Borrowed(source);
    }
    let mut out: Vec<char> = Vec::with_capacity(source.len());
    let mut last_comma: Option<usize> = None;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                last_comma = None;
                out.push(c);
                while let Some(s) = chars.next() {
                    out.push(s);
                    if s == '\\' {
                        if let Some(escaped) = chars.next() {
                            out.push(escaped);
                        }
                    } else if s == '"' {
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => {
                out.push(' ');
                while let Some(&n) = chars.peek() {
                    if n == '\n' || n == '\r' {
                        break;
                    }
                    out.push(' ');
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                out.extend([' ', ' ']);
                let mut previous = ' ';
                for n in chars.by_ref() {
                    out.push(if n == '\n' || n == '\r' { n } else { ' ' });
                    if previous == '*' && n == '/' {
                        break;
                    }
                    previous = n;
                }
            }
            ',' => {
                last_comma = Some(out.len());
                out.push(c);
            }
            '}' | ']' => {
                if let Some(index) = last_comma.take() {
                    out[index] = ' ';
                }
                out.push(c);
            }
            c if c.is_whitespace() => out.push(c),
            _ => {
                last_comma = None;
                out.push(c);
            }
        }
    }
    Cow::Owned(out.into_iter().collect())
}
