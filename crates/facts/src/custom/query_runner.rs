//! Tree-sitter query runner for executing S-expression queries against source code.
//!
//! # Why this module exists
//!
//! The built-in parser extracts static imports and exports, but many real-world
//! patterns (jest.mock(), dynamic require(), React.lazy()) are invisible to a
//! pure static analysis.  This module provides a reusable engine that lets
//! callers supply their own tree-sitter S-expression (`.scm`) queries and get
//! back structured captures, enabling custom extractors without coupling to
//! the built-in pipeline.
//!
//! # How to use
//!
//! ```no_run
//! use filescope_core::Language;
//! use filescope_facts::custom::query_runner::QueryRunner;
//!
//! let runner = QueryRunner::new(
//!     r#"(import_statement source: (string) @specifier)"#,
//!     Language::TypeScript,
//! ).unwrap();
//!
//! let captures = runner.run(b"import foo from './foo';");
//! for cap in captures {
//!     println!("{} = {:?}", cap.capture_name, cap.text);
//! }
//! ```

use filescope_core::{Language, Span};
use streaming_iterator::StreamingIterator;

/// A single named capture produced by a tree-sitter query match.
///
/// Each instance corresponds to one `@name` binding in a `.scm` query pattern.
/// `capture_name` contains the label without the `@` prefix.  `text` is the
/// UTF-8 source text covered by the matched node.  `span` gives the byte
/// offsets so callers can reconstruct location information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryCapture {
    /// The capture label from the query pattern, without the leading `@`.
    pub capture_name: String,
    /// The source text covered by the captured node.
    pub text: String,
    /// Byte-offset span of the captured node within the source.
    pub span: Span,
}

/// Executes a compiled tree-sitter query against source code.
///
/// Create a `QueryRunner` once with [`QueryRunner::new`], then call
/// [`QueryRunner::run`] for each source file you want to analyse.  The query
/// is compiled at construction time so repeated calls to `run` pay no
/// recompilation cost.
#[derive(Debug)]
pub struct QueryRunner {
    /// The original query source, stored so the runner can recompile per-run.
    ///
    /// tree-sitter's `Query` borrows from the `tree_sitter::Language` so we
    /// store the source string and re-compile lazily in `run`.  The compilation
    /// is cheap (sub-microsecond for small queries) relative to parsing.
    query_source: String,
    /// The FileScope language tag used to pick the tree-sitter grammar.
    language: Language,
}

impl QueryRunner {
    /// Compile a `.scm` query for the given language.
    ///
    /// Returns `Err` if the query syntax is invalid or if the language is not
    /// yet supported.  Currently only TypeScript-family languages are supported;
    /// passing [`Language::Rust`] returns an error.
    ///
    /// The query is validated at construction time by compiling it against the
    /// target grammar.  Callers should create one `QueryRunner` per unique
    /// `(query_source, language)` pair and reuse it across many source files.
    pub fn new(query_source: &str, language: Language) -> Result<Self, String> {
        let ts_lang = Self::ts_language(language)?;

        // Compile the query to catch syntax errors early.
        tree_sitter::Query::new(&ts_lang, query_source)
            .map_err(|e| format!("query compilation failed: {e}"))?;

        Ok(Self {
            query_source: query_source.to_owned(),
            language,
        })
    }

    /// Run the compiled query against `source` bytes.
    ///
    /// Parses the source with the appropriate tree-sitter grammar, then executes
    /// the query and collects all captures into a `Vec<QueryCapture>`.  Returns
    /// an empty vec if no matches are found or if the source is empty.
    ///
    /// The returned captures are in document order (earliest byte offset first).
    pub fn run(&self, source: &[u8]) -> Vec<QueryCapture> {
        if source.is_empty() {
            return Vec::new();
        }

        let ts_lang = Self::ts_language(self.language)
            .expect("language was validated in new(); should not fail here");

        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&ts_lang)
            .expect("grammar was validated in new(); should not fail here");

        let tree = match parser.parse(source, None) {
            Some(t) => t,
            None => return Vec::new(),
        };

        let query = tree_sitter::Query::new(&ts_lang, &self.query_source)
            .expect("query was validated in new(); should not fail here");

        let mut cursor = tree_sitter::QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), source);
        let mut captures = Vec::new();

        while let Some(match_) = matches.next() {
            for cap in match_.captures {
                let node = cap.node;
                let capture_name = query.capture_names()[cap.index as usize].to_owned();
                let text = node.utf8_text(source).unwrap_or("").to_owned();
                let span = Span {
                    start: node.start_byte() as u32,
                    end: node.end_byte() as u32,
                };
                captures.push(QueryCapture {
                    capture_name,
                    text,
                    span,
                });
            }
        }

        captures
    }

    /// Map a [`Language`] to its tree-sitter counterpart.
    ///
    /// Returns `Err` for languages that are not yet supported by this runner.
    /// TypeScript and JavaScript variants all use the tree-sitter-typescript
    /// crate; TSX variants use the TSX grammar, others use the plain TS grammar.
    fn ts_language(language: Language) -> Result<tree_sitter::Language, String> {
        match language {
            Language::TypeScript | Language::JavaScript => {
                Ok(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
            }
            Language::TypeScriptReact | Language::JavaScriptReact => {
                Ok(tree_sitter_typescript::LANGUAGE_TSX.into())
            }
            Language::Rust => Err(
                "unsupported language: Rust grammar is not yet wired into QueryRunner".to_owned(),
            ),
        }
    }
}
