//! Public option and result types for the strip pipeline.

/// Source language. v1 supports only TypeScript and TSX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Plain TypeScript (`.ts` / `.d.ts`).
    Typescript,
    /// TSX (`.tsx`) — TypeScript with JSX.
    Tsx,
}

/// Per-invocation options.
#[derive(Debug, Clone)]
pub struct StripOptions {
    /// Source language. Selects the tree-sitter grammar used for parsing.
    pub language: Language,
    /// When `true`, comment-only changes are also stripped. Defaults to `false`
    /// in the CLI (callers must opt in via `--strip-comments`).
    pub strip_comments: bool,
}

/// Output of a successful strip.
#[derive(Debug, Clone)]
pub struct StripOutput {
    /// The reconstructed file bytes.
    pub bytes: Vec<u8>,
    /// Sum of byte-range lengths emitted from the `after` file.
    ///
    /// `0` means the change was purely non-essential (formatter, trivia, or
    /// comments depending on options); the output equals `before` byte-for-byte.
    pub essential_byte_count: u64,
    /// Length of `bytes`, for convenience.
    pub total_byte_count: u64,
}
