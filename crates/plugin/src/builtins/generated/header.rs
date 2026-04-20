//! `@soll-generated` header parsing and generation.
//!
//! Every dist file managed by the generated-freshness plugin carries a small
//! structured comment block at the top that records which source files were
//! bundled into it and a hash of those inputs.  This module provides the
//! functions to read that block back out (`parse_header`), to create a new one
//! (`generate_header`), and to update a file in place (`replace_or_prepend_header`).
//!
//! The header format is language-agnostic: the actual comment delimiters come
//! from a [`CommentSyntax`] value so the same logic works for JS `//`, Python
//! `#`, CSS `/* … */`, and HTML `<!-- … -->` files.

use std::ops::Range;

use super::comment_syntax::CommentSyntax;

/// Maximum number of bytes scanned when looking for a `@soll-generated` header.
///
/// Limiting the scan prevents pathological performance on large generated files
/// where the header is absent.  4 KiB is more than large enough for any
/// realistic header.
const HEADER_BUDGET: usize = 4096;

/// The parsed contents of a `@soll-generated` header block.
///
/// Returned by [`parse_header`] when a complete header is found.  The
/// `byte_range` covers exactly the bytes that make up the header (not including
/// any trailing newline after `@end-soll-generated`), so callers can splice in
/// a replacement without having to re-scan.
#[derive(Debug, PartialEq)]
pub struct ParsedHeader {
    /// Repository-relative paths extracted from `@soll-source` lines, in the
    /// order they appear in the header.
    pub sources: Vec<String>,

    /// The hex string from the `@soll-hash` line, or `None` when the line is
    /// absent (tolerated for forward-compatibility).
    pub hash: Option<String>,

    /// The shell command from the `@soll-command` line, or `None` when the
    /// line is absent.  Used to tell users exactly how to regenerate a stale
    /// file.
    pub command: Option<String>,

    /// Byte range within the original content string that spans the entire
    /// header block, from the first byte of the opening tag line up to (but
    /// not including) the newline that follows `@end-soll-generated`.
    pub byte_range: Range<usize>,
}

/// Attempts to extract a `@soll-generated` header from the start of `content`.
///
/// # Why this function exists
///
/// The freshness collector reads dist files and needs to recover the stored
/// input hash without re-parsing the full file.  This function does that by
/// scanning only the first [`HEADER_BUDGET`] bytes.
///
/// # Parsing rules
///
/// 1. Skip a leading UTF-8 BOM (`\u{FEFF}`) and/or a shebang line (`#!…`).
/// 2. The very next non-empty logical region must start with a line containing
///    `@soll-generated`.
/// 3. Subsequent lines are parsed for `@soll-source <path>` and
///    `@soll-hash <hex>` tags using the provided comment syntax to strip
///    prefixes.
/// 4. The block ends at a line containing `@end-soll-generated`.
/// 5. If no closing tag is found, `None` is returned (incomplete header).
///
/// Returns `None` when no complete header is present.
pub fn parse_header(content: &str, syntax: &CommentSyntax) -> Option<ParsedHeader> {
    // Restrict scanning to the first HEADER_BUDGET bytes.  We must not split a
    // multi-byte character, so find the largest valid UTF-8 boundary within the
    // budget.
    let scan_len = if content.len() <= HEADER_BUDGET {
        content.len()
    } else {
        // Walk back from the budget limit until we land on a char boundary.
        let mut end = HEADER_BUDGET;
        while !content.is_char_boundary(end) {
            end -= 1;
        }
        end
    };
    let scan = &content[..scan_len];

    // Strip BOM from the scan window; the byte offset into the original content
    // is tracked separately so byte_range remains correct.
    let (scan, _bom_len) = if scan.starts_with('\u{FEFF}') {
        (&scan['\u{FEFF}'.len_utf8()..], '\u{FEFF}'.len_utf8())
    } else {
        (scan, 0)
    };

    // Walk lines, tracking byte positions relative to the *original* content.
    // We derive the absolute offset of each line start by computing the offset
    // of `scan` within `content`, then adding the per-line offset within `scan`.
    let scan_start_in_content = content.len() - content[_bom_len..].len();

    let mut lines = scan.split('\n').peekable();

    // Byte cursor inside `scan` (BOM already stripped).
    let mut cursor: usize = 0;

    // Skip shebang if present.
    if let Some(first) = lines.peek() {
        if first.starts_with("#!") {
            let shebang = lines.next().unwrap();
            cursor += shebang.len() + 1; // +1 for the '\n'
        }
    }

    // The next line must be the opening tag.
    let opening_line = lines.next()?;
    let header_start_in_scan = cursor;
    let header_start = scan_start_in_content + header_start_in_scan;

    // Determine whether this line, after stripping the comment prefix, contains
    // the opening tag.
    let opening_content = strip_comment_line(opening_line, syntax)?;
    if !opening_content.contains("@soll-generated") {
        return None;
    }
    // Advance cursor past the opening line (and its newline).
    cursor += opening_line.len() + 1;

    let mut sources: Vec<String> = Vec::new();
    let mut hash: Option<String> = None;
    let mut command: Option<String> = None;
    let mut found_close = false;
    let mut header_end_in_scan = cursor;

    for line in lines {
        let content_part = strip_comment_line(line, syntax);

        if let Some(c) = content_part {
            if c.contains("@end-soll-generated") {
                // The header ends at the last byte of the closing-tag line
                // (before its newline).
                header_end_in_scan = cursor + line.len();
                found_close = true;
                break;
            } else if let Some(path) = c.strip_prefix("@soll-source ") {
                sources.push(path.trim_end().to_string());
            } else if let Some(cmd) = c.strip_prefix("@soll-command ") {
                command = Some(cmd.trim_end().to_string());
            } else if let Some(hex) = c.strip_prefix("@soll-hash ") {
                hash = Some(hex.trim_end().to_string());
            }
        }

        cursor += line.len() + 1; // +1 for the '\n'
    }

    if !found_close {
        return None;
    }

    let byte_range = header_start..(scan_start_in_content + header_end_in_scan);

    Some(ParsedHeader {
        sources,
        hash,
        command,
        byte_range,
    })
}

/// Strips the comment prefix from a single line using the provided syntax.
///
/// For block comments the opening and closing delimiter lines (which carry no
/// `@soll-*` tags) will not start with the `line_prefix`, so this function
/// returns `None` for them — the caller simply skips those lines.
///
/// Returns the content after the prefix, or `None` if the prefix is absent.
fn strip_comment_line<'a>(line: &'a str, syntax: &CommentSyntax) -> Option<&'a str> {
    match syntax {
        CommentSyntax::Line(_) => syntax.strip_line_prefix(line),
        CommentSyntax::Block { open, close, .. } => {
            // Skip the bare open/close delimiter lines.
            let trimmed = line.trim();
            if trimmed == open.trim() || trimmed == close.trim() {
                // Return an empty string so the caller still advances, but
                // won't match any tag.
                return Some("");
            }
            syntax.strip_line_prefix(line)
        }
    }
}

/// Generates a `@soll-generated` header string for embedding in a dist file.
///
/// # Why this function exists
///
/// The stamp command needs to write (or rewrite) the header without knowing
/// the target file's comment style up front.  This function takes a
/// [`CommentSyntax`] so the caller can choose the right delimiters for each
/// file type.
///
/// # Source ordering
///
/// `sources` are sorted lexicographically before being written so the header
/// is deterministic regardless of the order the caller supplies them in.
///
/// # Format
///
/// ```text
/// // @soll-generated
/// // @soll-source src/a.ts
/// // @soll-source src/b.ts
/// // @soll-command bun run build
/// // @soll-hash a1b2c3d4e5f6a7b8
/// // @end-soll-generated
/// ```
///
/// When `command` is `None`, the `@soll-command` line is omitted entirely.
///
/// The returned string does **not** end with a newline; callers insert one
/// when joining the header with the rest of the file content.
pub fn generate_header(
    sources: &[&str],
    hash: &str,
    command: Option<&str>,
    syntax: &CommentSyntax,
) -> String {
    let mut sorted: Vec<&str> = sources.to_vec();
    sorted.sort_unstable();

    let mut lines: Vec<String> = Vec::with_capacity(sorted.len() + 4);
    lines.push("@soll-generated".to_string());
    for src in &sorted {
        lines.push(format!("@soll-source {src}"));
    }
    if let Some(cmd) = command {
        lines.push(format!("@soll-command {cmd}"));
    }
    lines.push(format!("@soll-hash {hash}"));
    lines.push("@end-soll-generated".to_string());

    let line_refs: Vec<&str> = lines.iter().map(String::as_str).collect();
    syntax.wrap_block(&line_refs)
}

/// Replaces an existing header in `content` or prepends a new one.
///
/// # Why this function exists
///
/// After re-bundling a dist file the stamp command must update the stored hash.
/// If the file already has a `@soll-generated` block this function splices in
/// the new header at the same position; otherwise it prepends the header after
/// any shebang or BOM so the file remains executable.
///
/// # Behaviour
///
/// - If [`parse_header`] finds a complete header, it is replaced byte-for-byte.
///   The character immediately after `byte_range.end` in the original content
///   is preserved, so existing newlines between the header and the file body
///   are kept intact.
/// - If no header is found, the new header is inserted at the earliest valid
///   position: after a shebang line (if present) and after a BOM (if present),
///   followed by a newline separator.
pub fn replace_or_prepend_header(
    content: &str,
    sources: &[&str],
    hash: &str,
    command: Option<&str>,
    syntax: &CommentSyntax,
) -> String {
    let new_header = generate_header(sources, hash, command, syntax);

    if let Some(parsed) = parse_header(content, syntax) {
        // Replace the existing header in-place.
        let before = &content[..parsed.byte_range.start];
        let after = &content[parsed.byte_range.end..];
        format!("{before}{new_header}{after}")
    } else {
        // No header found — prepend after shebang/BOM.
        let insert_at = find_prepend_offset(content);
        let before = &content[..insert_at];
        let after = &content[insert_at..];
        if before.is_empty() {
            format!("{new_header}\n{after}")
        } else {
            // `before` ends with a newline (the shebang line), so we only need
            // to add the separator after the new header.
            format!("{before}{new_header}\n{after}")
        }
    }
}

/// Computes the byte offset at which a new header should be prepended.
///
/// Returns the offset just after the shebang line (if any) and just after a
/// BOM (if any).  If neither is present, returns 0.
fn find_prepend_offset(content: &str) -> usize {
    let mut offset = 0;

    // Skip BOM.
    if content.starts_with('\u{FEFF}') {
        offset += '\u{FEFF}'.len_utf8();
    }

    // Skip shebang line.
    let rest = &content[offset..];
    if rest.starts_with("#!") {
        if let Some(nl) = rest.find('\n') {
            offset += nl + 1; // include the newline
        } else {
            offset += rest.len();
        }
    }

    offset
}

#[cfg(test)]
mod tests {
    use super::super::comment_syntax::CommentSyntax;
    use super::*;

    #[test]
    fn header_parse_complete_js_header() {
        let input = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let header = parse_header(input, &syntax);
        assert!(header.is_some());
        let h = header.unwrap();
        assert_eq!(h.sources, vec!["src/index.ts"]);
        assert_eq!(h.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
        assert_eq!(h.byte_range, 0..input.find("\nconst").unwrap());
    }

    #[test]
    fn header_parse_multiple_sources() {
        let input = "// @soll-generated\n// @soll-source a.ts\n// @soll-source b.ts\n// @soll-hash abcdef0123456789\n// @end-soll-generated\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let h = parse_header(input, &syntax).unwrap();
        assert_eq!(h.sources, vec!["a.ts", "b.ts"]);
    }

    #[test]
    fn header_parse_no_header() {
        let input = "const x = 1;\n// not a header\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        assert!(parse_header(input, &syntax).is_none());
    }

    #[test]
    fn header_parse_incomplete_header() {
        let input = "// @soll-generated\n// @soll-source src/index.ts\n// missing end tag\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        assert!(parse_header(input, &syntax).is_none());
    }

    #[test]
    fn header_parse_after_shebang() {
        let input = "#!/usr/bin/env node\n// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let h = parse_header(input, &syntax).unwrap();
        assert_eq!(h.sources, vec!["src/index.ts"]);
    }

    #[test]
    fn header_parse_hash_comment() {
        let input = "# @soll-generated\n# @soll-source src/main.py\n# @soll-hash a1b2c3d4e5f6a7b8\n# @end-soll-generated\n";
        let syntax = CommentSyntax::for_extension("py").unwrap();
        let h = parse_header(input, &syntax).unwrap();
        assert_eq!(h.sources, vec!["src/main.py"]);
    }

    #[test]
    fn header_generate_js() {
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let header = generate_header(&["src/a.ts", "src/b.ts"], "a1b2c3d4e5f6a7b8", None, &syntax);
        let expected = "// @soll-generated\n// @soll-source src/a.ts\n// @soll-source src/b.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated";
        assert_eq!(header, expected);
    }

    #[test]
    fn header_generate_sources_sorted() {
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let header = generate_header(&["z.ts", "a.ts"], "0000000000000000", None, &syntax);
        assert!(header.contains("@soll-source a.ts\n// @soll-source z.ts"));
    }

    #[test]
    fn header_generate_with_command() {
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let header = generate_header(
            &["src/a.ts"],
            "a1b2c3d4e5f6a7b8",
            Some("bun run build"),
            &syntax,
        );
        let expected = "// @soll-generated\n// @soll-source src/a.ts\n// @soll-command bun run build\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated";
        assert_eq!(header, expected);
    }

    #[test]
    fn header_generate_without_command() {
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let header = generate_header(&["src/a.ts"], "a1b2c3d4e5f6a7b8", None, &syntax);
        assert!(!header.contains("@soll-command"));
    }

    #[test]
    fn header_parse_with_command() {
        let input = "// @soll-generated\n// @soll-source src/index.ts\n// @soll-command bun run build\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let h = parse_header(input, &syntax).unwrap();
        assert_eq!(h.sources, vec!["src/index.ts"]);
        assert_eq!(h.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
        assert_eq!(h.command.as_deref(), Some("bun run build"));
    }

    #[test]
    fn header_replace_existing() {
        let original = "// @soll-generated\n// @soll-source old.ts\n// @soll-hash 0000000000000000\n// @end-soll-generated\nconst x = 1;";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let result =
            replace_or_prepend_header(original, &["new.ts"], "aaaaaaaaaaaaaaaa", None, &syntax);
        assert!(result.starts_with("// @soll-generated\n// @soll-source new.ts\n// @soll-hash aaaaaaaaaaaaaaaa\n// @end-soll-generated\n"));
        assert!(result.ends_with("const x = 1;"));
    }

    #[test]
    fn header_prepend_to_clean_file() {
        let original = "const x = 1;\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let result =
            replace_or_prepend_header(original, &["src.ts"], "abcdef0123456789", None, &syntax);
        assert!(result.starts_with("// @soll-generated\n"));
        assert!(result.ends_with("\nconst x = 1;\n"));
    }

    #[test]
    fn header_prepend_after_shebang() {
        let original = "#!/usr/bin/env node\nconst x = 1;\n";
        let syntax = CommentSyntax::for_extension("js").unwrap();
        let result =
            replace_or_prepend_header(original, &["src.ts"], "abcdef0123456789", None, &syntax);
        assert!(result.starts_with("#!/usr/bin/env node\n// @soll-generated\n"));
    }
}
