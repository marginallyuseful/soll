//! Comment syntax detection for generated-file headers.
//!
//! The generated-freshness plugin embeds `@soll-generated` headers in dist
//! files. Because every language uses different comment delimiters, this module
//! provides a single place to look up the right syntax for a given file
//! extension so the rest of the plugin can stay language-agnostic.

use std::path::Path;

/// The comment style used by a particular file type.
///
/// Two shapes exist in practice:
/// - [`CommentSyntax::Line`] — every header line is prefixed with the same
///   token (e.g. `//` for Rust/JS, `#` for Python).
/// - [`CommentSyntax::Block`] — the comment is delimited by an opening and
///   closing token with an optional per-line prefix in between (e.g. `/* … */`
///   for CSS, `<!-- … -->` for HTML).
///
/// Use [`CommentSyntax::for_path`] or [`CommentSyntax::for_extension`] to
/// obtain the right variant for a file, then call [`CommentSyntax::wrap_line`],
/// [`CommentSyntax::wrap_block`], or [`CommentSyntax::strip_line_prefix`] to
/// format or parse header content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommentSyntax {
    /// A line-comment prefix such as `//` or `#`.
    ///
    /// Each line of the header is prefixed with this string followed by a
    /// single space before the content.
    Line(String),

    /// A block-comment delimiter triple.
    ///
    /// `open` is written on its own line before the content, `close` is written
    /// on its own line after the content, and `line_prefix` is prepended to
    /// every content line in between.
    Block {
        /// Token that opens the block (e.g. `/*` or `<!--`).
        open: String,
        /// Prefix prepended to each content line inside the block (e.g. ` *`).
        line_prefix: String,
        /// Token that closes the block (e.g. ` */` or `-->`).
        close: String,
    },
}

impl CommentSyntax {
    /// Returns the comment syntax for the given file extension, or `None` if
    /// the extension is not recognised.
    ///
    /// `ext` should be the bare extension without a leading dot (e.g. `"rs"`
    /// not `".rs"`). The lookup is case-sensitive; callers should normalise to
    /// lower-case if needed.
    pub fn for_extension(ext: &str) -> Option<Self> {
        match ext {
            // C-style line comments — the most common case across JS/TS/Rust/Go/etc.
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "rs" | "kt" | "kts"
            | "go" | "c" | "h" | "cpp" | "hpp" | "cc" | "java" | "swift" | "scss" | "sass" => {
                Some(CommentSyntax::Line("//".to_string()))
            }

            // Hash-style line comments — scripting languages and config formats.
            "py" | "rb" | "sh" | "bash" | "zsh" | "yml" | "yaml" | "toml" | "dockerfile"
            | "makefile" | "r" | "pl" | "pm" => Some(CommentSyntax::Line("#".to_string())),

            // CSS block comments — no line-comment syntax in standard CSS.
            "css" => Some(CommentSyntax::Block {
                open: "/*".to_string(),
                line_prefix: " *".to_string(),
                close: " */".to_string(),
            }),

            // HTML / XML / Markdown block comments.
            "html" | "htm" | "xml" | "svg" | "md" | "markdown" => Some(CommentSyntax::Block {
                open: "<!--".to_string(),
                line_prefix: "    ".to_string(),
                close: "-->".to_string(),
            }),

            _ => None,
        }
    }

    /// Returns the comment syntax for the given file path by inspecting its
    /// extension.
    ///
    /// Convenience wrapper around [`Self::for_extension`]. Returns `None` when
    /// the path has no extension or the extension is not recognised.
    pub fn for_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        Self::for_extension(&ext.to_lowercase())
    }

    /// Wraps a single line of content in the appropriate comment syntax.
    ///
    /// For [`CommentSyntax::Line`] the result is `"<prefix> <content>"`.
    /// For [`CommentSyntax::Block`] the block delimiters are included, making
    /// this suitable for single-line block comments:
    /// `"<open>\n<line_prefix> <content>\n<close>"`.
    pub fn wrap_line(&self, content: &str) -> String {
        match self {
            CommentSyntax::Line(prefix) => format!("{prefix} {content}"),
            CommentSyntax::Block {
                open,
                line_prefix,
                close,
            } => format!("{open}\n{line_prefix} {content}\n{close}"),
        }
    }

    /// Wraps multiple lines of content in the appropriate comment syntax.
    ///
    /// For [`CommentSyntax::Line`] each line is prefixed individually:
    /// ```text
    /// // line one
    /// // line two
    /// ```
    ///
    /// For [`CommentSyntax::Block`] the block opens and closes around all
    /// lines:
    /// ```text
    /// /*
    ///  * line one
    ///  * line two
    ///  */
    /// ```
    pub fn wrap_block(&self, lines: &[&str]) -> String {
        match self {
            CommentSyntax::Line(prefix) => lines
                .iter()
                .map(|l| format!("{prefix} {l}"))
                .collect::<Vec<_>>()
                .join("\n"),
            CommentSyntax::Block {
                open,
                line_prefix,
                close,
            } => {
                let mut out = String::from(open.as_str());
                for l in lines {
                    out.push('\n');
                    out.push_str(line_prefix);
                    out.push(' ');
                    out.push_str(l);
                }
                out.push('\n');
                out.push_str(close);
                out
            }
        }
    }

    /// Strips the comment prefix from a single source line.
    ///
    /// For [`CommentSyntax::Line`] the prefix and the single space that
    /// follows it are removed. Returns `None` if the line does not start with
    /// the expected prefix.
    ///
    /// For [`CommentSyntax::Block`] the `line_prefix` and the trailing space
    /// are removed. Returns `None` if the line does not start with the
    /// `line_prefix`. This is useful when iterating over the interior lines of
    /// a block comment to recover the raw content.
    pub fn strip_line_prefix<'a>(&self, line: &'a str) -> Option<&'a str> {
        match self {
            CommentSyntax::Line(prefix) => {
                let with_space = format!("{prefix} ");
                line.strip_prefix(with_space.as_str())
            }
            CommentSyntax::Block { line_prefix, .. } => {
                let with_space = format!("{line_prefix} ");
                line.strip_prefix(with_space.as_str())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    // --- for_extension ---

    #[test]
    fn js_extensions_return_line_double_slash() {
        for ext in &["js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx"] {
            assert_eq!(
                CommentSyntax::for_extension(ext),
                Some(CommentSyntax::Line("//".to_string())),
                "expected // for .{ext}"
            );
        }
    }

    #[test]
    fn systems_lang_extensions_return_line_double_slash() {
        for ext in &[
            "rs", "kt", "kts", "go", "c", "h", "cpp", "hpp", "cc", "java", "swift",
        ] {
            assert_eq!(
                CommentSyntax::for_extension(ext),
                Some(CommentSyntax::Line("//".to_string())),
                "expected // for .{ext}"
            );
        }
    }

    #[test]
    fn style_extensions_with_line_comments_return_double_slash() {
        for ext in &["scss", "sass"] {
            assert_eq!(
                CommentSyntax::for_extension(ext),
                Some(CommentSyntax::Line("//".to_string())),
                "expected // for .{ext}"
            );
        }
    }

    #[test]
    fn scripting_and_config_extensions_return_hash() {
        for ext in &[
            "py",
            "rb",
            "sh",
            "bash",
            "zsh",
            "yml",
            "yaml",
            "toml",
            "dockerfile",
            "makefile",
            "r",
            "pl",
            "pm",
        ] {
            assert_eq!(
                CommentSyntax::for_extension(ext),
                Some(CommentSyntax::Line("#".to_string())),
                "expected # for .{ext}"
            );
        }
    }

    #[test]
    fn css_returns_block_syntax() {
        assert_eq!(
            CommentSyntax::for_extension("css"),
            Some(CommentSyntax::Block {
                open: "/*".to_string(),
                line_prefix: " *".to_string(),
                close: " */".to_string(),
            })
        );
    }

    #[test]
    fn html_family_returns_block_syntax() {
        for ext in &["html", "htm", "xml", "svg", "md", "markdown"] {
            assert_eq!(
                CommentSyntax::for_extension(ext),
                Some(CommentSyntax::Block {
                    open: "<!--".to_string(),
                    line_prefix: "    ".to_string(),
                    close: "-->".to_string(),
                }),
                "expected <!-- --> for .{ext}"
            );
        }
    }

    #[test]
    fn unknown_extension_returns_none() {
        assert_eq!(CommentSyntax::for_extension("xyz"), None);
        assert_eq!(CommentSyntax::for_extension(""), None);
    }

    // --- for_path ---

    #[test]
    fn for_path_uses_file_extension() {
        let path = Path::new("src/lib.rs");
        assert_eq!(
            CommentSyntax::for_path(path),
            Some(CommentSyntax::Line("//".to_string()))
        );
    }

    #[test]
    fn for_path_normalises_extension_to_lowercase() {
        let path = Path::new("Styles.CSS");
        assert_eq!(
            CommentSyntax::for_path(path),
            Some(CommentSyntax::Block {
                open: "/*".to_string(),
                line_prefix: " *".to_string(),
                close: " */".to_string(),
            })
        );
    }

    #[test]
    fn for_path_returns_none_for_no_extension() {
        let path = Path::new("Makefile");
        // "Makefile" has no extension, so None is expected.
        assert_eq!(CommentSyntax::for_path(path), None);
    }

    // --- wrap_line ---

    #[test]
    fn wrap_line_line_syntax_prefixes_content() {
        let syntax = CommentSyntax::Line("//".to_string());
        assert_eq!(syntax.wrap_line("hello"), "// hello");
    }

    #[test]
    fn wrap_line_hash_syntax_prefixes_content() {
        let syntax = CommentSyntax::Line("#".to_string());
        assert_eq!(syntax.wrap_line("generated"), "# generated");
    }

    #[test]
    fn wrap_line_block_syntax_produces_single_block() {
        let syntax = CommentSyntax::Block {
            open: "/*".to_string(),
            line_prefix: " *".to_string(),
            close: " */".to_string(),
        };
        assert_eq!(syntax.wrap_line("hello"), "/*\n * hello\n */");
    }

    #[test]
    fn wrap_line_html_block_syntax() {
        let syntax = CommentSyntax::Block {
            open: "<!--".to_string(),
            line_prefix: "    ".to_string(),
            close: "-->".to_string(),
        };
        assert_eq!(syntax.wrap_line("hello"), "<!--\n     hello\n-->");
    }

    // --- wrap_block ---

    #[test]
    fn wrap_block_line_syntax_prefixes_each_line() {
        let syntax = CommentSyntax::Line("//".to_string());
        let result = syntax.wrap_block(&["line one", "line two"]);
        assert_eq!(result, "// line one\n// line two");
    }

    #[test]
    fn wrap_block_css_block_syntax() {
        let syntax = CommentSyntax::Block {
            open: "/*".to_string(),
            line_prefix: " *".to_string(),
            close: " */".to_string(),
        };
        let result = syntax.wrap_block(&["line one", "line two"]);
        assert_eq!(result, "/*\n * line one\n * line two\n */");
    }

    #[test]
    fn wrap_block_empty_lines_slice() {
        let syntax = CommentSyntax::Line("//".to_string());
        assert_eq!(syntax.wrap_block(&[]), "");
    }

    #[test]
    fn wrap_block_single_line() {
        let syntax = CommentSyntax::Line("#".to_string());
        assert_eq!(syntax.wrap_block(&["only"]), "# only");
    }

    // --- strip_line_prefix ---

    #[test]
    fn strip_line_prefix_removes_double_slash_prefix() {
        let syntax = CommentSyntax::Line("//".to_string());
        assert_eq!(syntax.strip_line_prefix("// content"), Some("content"));
    }

    #[test]
    fn strip_line_prefix_returns_none_when_prefix_absent() {
        let syntax = CommentSyntax::Line("//".to_string());
        assert_eq!(syntax.strip_line_prefix("# content"), None);
        assert_eq!(syntax.strip_line_prefix("content"), None);
    }

    #[test]
    fn strip_line_prefix_block_syntax_removes_line_prefix() {
        let syntax = CommentSyntax::Block {
            open: "/*".to_string(),
            line_prefix: " *".to_string(),
            close: " */".to_string(),
        };
        assert_eq!(syntax.strip_line_prefix(" * content"), Some("content"));
    }

    #[test]
    fn strip_line_prefix_block_returns_none_when_prefix_absent() {
        let syntax = CommentSyntax::Block {
            open: "/*".to_string(),
            line_prefix: " *".to_string(),
            close: " */".to_string(),
        };
        assert_eq!(syntax.strip_line_prefix("content"), None);
    }

    #[test]
    fn strip_line_prefix_hash_syntax() {
        let syntax = CommentSyntax::Line("#".to_string());
        assert_eq!(syntax.strip_line_prefix("# value"), Some("value"));
        assert_eq!(syntax.strip_line_prefix("// value"), None);
    }
}
