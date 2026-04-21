/// Strips JSONC extensions from a string, producing valid JSON.
///
/// JSONC (JSON with Comments) is commonly used for configuration files like
/// `wrangler.jsonc` and `tsconfig.json`. This function converts JSONC to
/// standard JSON so it can be parsed by `serde_json::from_str()`.
///
/// Handles:
/// - Single-line comments (`// ...` to end of line)
/// - Block comments (`/* ... */`)
/// - Trailing commas before `}` or `]`
///
/// Does NOT handle comments inside JSON string values (strings are
/// passed through verbatim). This is sufficient for configuration
/// files like wrangler.jsonc.
///
/// # Examples
///
/// ```
/// use soll_core::jsonc::strip_jsonc_comments;
///
/// let jsonc = r#"{ "name": "my-worker", /* comment */ }"#;
/// let json = strip_jsonc_comments(jsonc);
/// let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
/// assert_eq!(parsed["name"], "my-worker");
/// ```
pub fn strip_jsonc_comments(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        let b = bytes[i];

        // --- JSON string literal: pass through verbatim ---
        if b == b'"' {
            out.push('"');
            i += 1;
            i = copy_json_string(bytes, i, &mut out);
            continue;
        }

        // --- Single-line comment: skip to end of line ---
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i + 2);
            continue;
        }

        // --- Block comment: skip to closing `*/` ---
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i + 2);
            continue;
        }

        // --- Trailing comma detection ---
        // When we see a comma, look ahead (skipping whitespace and comments)
        // for `}` or `]`. If found, drop the comma.
        if b == b',' {
            let next = skip_whitespace_and_comments(bytes, i + 1);
            if next < len && (bytes[next] == b'}' || bytes[next] == b']') {
                // Drop the trailing comma — don't push it.
                i += 1;
                continue;
            }
        }

        out.push(b as char);
        i += 1;
    }

    out
}

/// Copies a JSON string body (everything after the opening `"`) into `out`,
/// including the closing `"`. Handles backslash escapes so that `\"` does
/// not end the string early. Returns the index past the closing quote.
fn copy_json_string(bytes: &[u8], start: usize, out: &mut String) -> usize {
    let mut i = start;
    let len = bytes.len();
    while i < len {
        let b = bytes[i];
        if b == b'\\' && i + 1 < len {
            // Escaped character — copy both bytes and skip.
            out.push(b as char);
            out.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }
        out.push(b as char);
        i += 1;
        if b == b'"' {
            return i;
        }
    }
    // Unterminated string — return what we have.
    i
}

/// Advances past a `//` line comment (the `//` has already been consumed).
/// Returns the index of the first character after the newline (or the end
/// of input if there is no newline).
fn skip_line_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let len = bytes.len();
    while i < len {
        if bytes[i] == b'\n' {
            // Keep the newline in the output stream (it's just whitespace
            // that doesn't change JSON semantics, but preserves line
            // structure for error messages from downstream parsers).
            return i; // caller will see the `\n` as a regular char
        }
        i += 1;
    }
    i
}

/// Advances past a `/* ... */` block comment (the `/*` has already been
/// consumed). Returns the index of the first character after `*/`, or
/// the end of input if the comment is never closed.
fn skip_block_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let len = bytes.len();
    while i + 1 < len {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return i + 2;
        }
        i += 1;
    }
    // Unclosed block comment — consume to end.
    len
}

/// Skips whitespace and comments starting at `start`, returning the index
/// of the next non-whitespace, non-comment character. Used for trailing-
/// comma lookahead so that `[1, /* comment */ ]` also drops the comma.
fn skip_whitespace_and_comments(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    let len = bytes.len();
    while i < len {
        let b = bytes[i];
        // Whitespace
        if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
            i += 1;
            continue;
        }
        // Line comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i + 2);
            continue;
        }
        // Block comment
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i = skip_block_comment(bytes, i + 2);
            continue;
        }
        break;
    }
    i
}
