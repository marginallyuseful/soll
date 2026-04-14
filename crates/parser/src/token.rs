//! Token types and lexer for the lightweight TypeScript import/export parser.
//!
//! The lexer tokenises TypeScript/TSX source into a minimal token stream
//! sufficient to parse static import and export statements. It tracks brace
//! depth to support skipping non-import/export code and finding the next
//! top-level `import` or `export` keyword.
//!
//! Performance-critical paths use `memchr` for bulk scanning and lookup tables
//! for character classification, following OXC's design principles.

use memchr::{memchr, memchr2};
use soll_core::Span;

/// The kind of token produced by the lexer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    // ── Keywords ──────────────────────────────────────────────────────────
    /// `import` keyword.
    Import,
    /// `export` keyword.
    Export,
    /// `from` keyword.
    From,
    /// `as` keyword.
    As,
    /// `default` keyword.
    Default,
    /// `type` keyword (contextual — may also be an identifier).
    Type,
    /// `const` keyword.
    Const,
    /// `let` keyword.
    Let,
    /// `var` keyword.
    Var,
    /// `function` keyword.
    Function,
    /// `class` keyword.
    Class,
    /// `interface` keyword.
    Interface,
    /// `enum` keyword.
    Enum,

    // ── Literals ──────────────────────────────────────────────────────────
    /// A string literal (`'...'` or `"..."`). Span includes the quotes.
    StringLiteral,
    /// An identifier that did not match any keyword.
    Ident,

    // ── Punctuation ──────────────────────────────────────────────────────
    /// `*`
    Star,
    /// `,`
    Comma,
    /// `;`
    Semicolon,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `@`
    At,
    /// `.`
    Dot,
    /// `=`
    Eq,

    // ── Control ──────────────────────────────────────────────────────────
    /// End of input.
    EOF,
}

/// A token with its kind and byte-offset span into the source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    /// What kind of token this is.
    pub kind: TokenKind,
    /// Byte-offset span into the original source string.
    pub span: Span,
}

// ── Lookup tables (generated at compile time) ────────────────────────────────

/// Lookup table: `IDENT_START[b]` is `true` if `b` can start an identifier.
static IDENT_START: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0u16;
    while i < 256 {
        let b = i as u8;
        t[i as usize] = b.is_ascii_alphabetic() || b == b'_' || b == b'$';
        i += 1;
    }
    t
};

/// Lookup table: `IDENT_CONT[b]` is `true` if `b` can continue an identifier.
static IDENT_CONT: [bool; 256] = {
    let mut t = [false; 256];
    let mut i = 0u16;
    while i < 256 {
        let b = i as u8;
        t[i as usize] = b.is_ascii_alphanumeric() || b == b'_' || b == b'$';
        i += 1;
    }
    t
};

/// Lookup table for the fast skip scanner at brace depth > 0.
/// Only structural bytes need handling: braces, quotes, backtick, slash.
/// Identifiers are irrelevant inside blocks — just skip them byte by byte.
static SKIP_STRUCTURAL: [bool; 256] = {
    let mut t = [false; 256];
    t[b'{' as usize] = true;
    t[b'}' as usize] = true;
    t[b'\'' as usize] = true;
    t[b'"' as usize] = true;
    t[b'`' as usize] = true;
    t[b'/' as usize] = true;
    t
};

/// Lookup table for the fast skip scanner at brace depth 0.
/// Only adds `i` and `e` (the first chars of `import`/`export`) on top
/// of structural bytes. Other identifier characters are skipped byte by
/// byte — they can never start a keyword we care about.
static SKIP_TOP_LEVEL: [bool; 256] = {
    let mut t = SKIP_STRUCTURAL;
    t[b'i' as usize] = true;
    t[b'e' as usize] = true;
    t
};

/// Lookup table: `WHITESPACE[b]` is `true` for ASCII whitespace bytes.
static WHITESPACE: [bool; 256] = {
    let mut t = [false; 256];
    t[b' ' as usize] = true;
    t[b'\t' as usize] = true;
    t[b'\r' as usize] = true;
    t[b'\n' as usize] = true;
    t
};

/// Lexer that tokenises TypeScript/TSX source into a stream of tokens.
///
/// Tracks brace depth so callers can skip non-import/export code and
/// locate the next top-level `import` or `export` keyword efficiently.
pub struct Lexer<'a> {
    /// Raw source bytes.
    source: &'a [u8],
    /// Current byte position in `source`.
    pos: usize,
    /// Current brace nesting depth (`{` increments, `}` decrements).
    brace_depth: u32,
    /// Saved position for single-token lookahead via [`peek`].
    peek_pos: Option<usize>,
    /// Saved brace depth after reading the peeked token.
    peek_depth: Option<u32>,
    /// Cached peek token.
    peek_token: Option<Token>,
    /// The kind of the most recently emitted token (for regex disambiguation).
    prev_kind: Option<TokenKind>,
}

impl<'a> Lexer<'a> {
    /// Create a new lexer over the given source string.
    pub fn new(source: &'a str) -> Self {
        Self {
            source: source.as_bytes(),
            pos: 0,
            brace_depth: 0,
            peek_pos: None,
            peek_depth: None,
            peek_token: None,
            prev_kind: None,
        }
    }

    /// Advance to the next token.
    #[inline]
    pub fn next_token(&mut self) -> Token {
        if let Some(tok) = self.peek_token.take() {
            self.pos = self.peek_pos.unwrap();
            self.peek_pos = None;
            self.brace_depth = self.peek_depth.unwrap();
            self.peek_depth = None;
            self.prev_kind = Some(tok.kind);
            return tok;
        }
        let tok = self.read_token();
        self.prev_kind = Some(tok.kind);
        tok
    }

    /// Peek at the next token without consuming it.
    pub fn peek(&mut self) -> Token {
        if let Some(tok) = self.peek_token {
            return tok;
        }
        let saved_pos = self.pos;
        let saved_depth = self.brace_depth;
        let tok = self.read_token();
        self.peek_token = Some(tok);
        self.peek_pos = Some(self.pos);
        self.peek_depth = Some(self.brace_depth);
        self.pos = saved_pos;
        self.brace_depth = saved_depth;
        tok
    }

    /// Current brace nesting depth (0 = top level).
    #[inline]
    pub fn brace_depth(&self) -> u32 {
        self.brace_depth
    }

    /// Skip forward until the next top-level (`brace_depth==0`) `Import` or
    /// `Export` token, or `EOF`.
    ///
    /// Split into two dedicated loops: a tight inner loop for depth > 0
    /// (no keyword checks, no depth-branch per byte) and an outer loop
    /// for depth 0 that additionally checks `i`/`e` for keywords.
    pub fn skip_to_next_top_level_import_export(&mut self) -> Token {
        self.peek_token = None;
        self.peek_pos = None;
        self.peek_depth = None;

        let src = self.source;
        let len = src.len();

        while self.pos < len {
            // ── Depth > 0: tight structural-only inner loop ──────────────
            // No keyword checks, no depth-selection branch per byte.
            // This is the hot path — most file content is inside braces.
            while self.brace_depth > 0 && self.pos < len {
                let b = src[self.pos];
                if !SKIP_STRUCTURAL[b as usize] {
                    self.pos += 1;
                    continue;
                }
                match b {
                    b'{' => {
                        self.brace_depth += 1;
                        self.pos += 1;
                    }
                    b'}' => {
                        self.brace_depth -= 1;
                        self.pos += 1;
                    }
                    b'\'' | b'"' => self.skip_string(b),
                    b'`' => self.skip_template_literal(),
                    b'/' => self.skip_slash_in_skip_mode(len),
                    _ => self.pos += 1,
                }
            }

            if self.pos >= len {
                break;
            }

            // ── Depth 0: check for import/export keywords ────────────────
            let b = src[self.pos];
            if !SKIP_TOP_LEVEL[b as usize] {
                self.pos += 1;
                continue;
            }

            match b {
                b'{' => {
                    self.brace_depth = 1;
                    self.pos += 1;
                    // Jump back to inner loop.
                }
                b'\'' | b'"' => self.skip_string(b),
                b'`' => self.skip_template_literal(),
                b'/' => self.skip_slash_in_skip_mode(len),
                b'i' => {
                    if self.pos + 6 <= len
                        && &src[self.pos..self.pos + 6] == b"import"
                        && (self.pos + 6 >= len || !IDENT_CONT[src[self.pos + 6] as usize])
                    {
                        let start = self.pos;
                        self.pos += 6;
                        self.prev_kind = Some(TokenKind::Import);
                        return Token {
                            kind: TokenKind::Import,
                            span: Span {
                                start: start as u32,
                                end: self.pos as u32,
                            },
                        };
                    }
                    self.skip_identifier();
                }
                b'e' => {
                    if self.pos + 6 <= len
                        && &src[self.pos..self.pos + 6] == b"export"
                        && (self.pos + 6 >= len || !IDENT_CONT[src[self.pos + 6] as usize])
                    {
                        let start = self.pos;
                        self.pos += 6;
                        self.prev_kind = Some(TokenKind::Export);
                        return Token {
                            kind: TokenKind::Export,
                            span: Span {
                                start: start as u32,
                                end: self.pos as u32,
                            },
                        };
                    }
                    self.skip_identifier();
                }
                _ => self.pos += 1,
            }
        }

        self.prev_kind = Some(TokenKind::EOF);
        Token {
            kind: TokenKind::EOF,
            span: Span {
                start: self.pos as u32,
                end: self.pos as u32,
            },
        }
    }

    /// Handle `/` during skip mode: line comment, block comment, or skip.
    #[inline]
    fn skip_slash_in_skip_mode(&mut self, len: usize) {
        if self.pos + 1 < len {
            match self.source[self.pos + 1] {
                b'/' => {
                    self.pos += 2;
                    match memchr(b'\n', &self.source[self.pos..]) {
                        Some(offset) => self.pos += offset + 1,
                        None => self.pos = len,
                    }
                }
                b'*' => {
                    self.pos += 2;
                    self.skip_block_comment();
                }
                _ => self.pos += 1,
            }
        } else {
            self.pos += 1;
        }
    }

    /// Skip past an identifier without producing a token.
    #[inline]
    fn skip_identifier(&mut self) {
        self.pos += 1;
        while self.pos < self.source.len() && IDENT_CONT[self.source[self.pos] as usize] {
            self.pos += 1;
        }
    }

    /// Return the source text for a given span.
    #[inline]
    pub fn span_text(&self, span: Span) -> &'a str {
        // Safety: all spans produced by this lexer point into valid UTF-8.
        unsafe {
            std::str::from_utf8_unchecked(
                self.source
                    .get_unchecked(span.start as usize..span.end as usize),
            )
        }
    }

    // ── Private: token reading ───────────────────────────────────────────

    /// Read the next token from the source, advancing `self.pos`.
    /// Uses a loop instead of recursion to avoid stack overhead.
    #[inline]
    fn read_token(&mut self) -> Token {
        loop {
            self.skip_whitespace_and_comments();

            if self.pos >= self.source.len() {
                return Token {
                    kind: TokenKind::EOF,
                    span: Span {
                        start: self.pos as u32,
                        end: self.pos as u32,
                    },
                };
            }

            let start = self.pos;
            let b = self.source[self.pos];

            match b {
                // String literals
                b'\'' | b'"' => return self.read_string_literal(start),

                // Template literals — skip entirely, loop to get next real token.
                b'`' => {
                    self.skip_template_literal();
                    continue;
                }

                // Punctuation — single-char tokens
                b'*' => return self.single_char_token(TokenKind::Star, start),
                b',' => return self.single_char_token(TokenKind::Comma, start),
                b';' => return self.single_char_token(TokenKind::Semicolon, start),
                b'{' => {
                    self.brace_depth += 1;
                    return self.single_char_token(TokenKind::LBrace, start);
                }
                b'}' => {
                    self.brace_depth = self.brace_depth.saturating_sub(1);
                    return self.single_char_token(TokenKind::RBrace, start);
                }
                b'(' => return self.single_char_token(TokenKind::LParen, start),
                b')' => return self.single_char_token(TokenKind::RParen, start),
                b'@' => return self.single_char_token(TokenKind::At, start),
                b'.' => return self.single_char_token(TokenKind::Dot, start),
                b'=' => return self.single_char_token(TokenKind::Eq, start),

                // Forward slash — regex or division, skip either way.
                b'/' => {
                    let is_division = self.prev_kind.is_some_and(is_expression_end);
                    if is_division {
                        self.pos += 1;
                    } else {
                        self.skip_regex_literal();
                    }
                    continue;
                }

                // Identifiers and keywords
                _ if IDENT_START[b as usize] => return self.read_identifier(start),

                // Unrecognized byte — skip and loop.
                _ => {
                    self.pos += 1;
                    continue;
                }
            }
        }
    }

    /// Skip whitespace and comments (line and block).
    /// Uses memchr for bulk scanning of line comments and block comments.
    #[inline]
    fn skip_whitespace_and_comments(&mut self) {
        loop {
            // Skip whitespace using lookup table.
            while self.pos < self.source.len() && WHITESPACE[self.source[self.pos] as usize] {
                self.pos += 1;
            }

            if self.pos + 1 < self.source.len() && self.source[self.pos] == b'/' {
                match self.source[self.pos + 1] {
                    // Line comment: // ... \n — use memchr for bulk skip.
                    b'/' => {
                        self.pos += 2;
                        let remaining = &self.source[self.pos..];
                        match memchr(b'\n', remaining) {
                            Some(offset) => self.pos += offset,
                            None => self.pos = self.source.len(),
                        }
                        continue;
                    }
                    // Block comment: /* ... */ — use memchr to find `*`.
                    b'*' => {
                        self.pos += 2;
                        self.skip_block_comment();
                        continue;
                    }
                    _ => {}
                }
            }

            break;
        }
    }

    /// Skip past the end of a block comment (after `/*` has been consumed).
    /// Uses memchr to search for `*` in bulk, then checks for `/`.
    #[inline]
    fn skip_block_comment(&mut self) {
        loop {
            let remaining = &self.source[self.pos..];
            match memchr(b'*', remaining) {
                Some(offset) => {
                    self.pos += offset + 1;
                    if self.pos < self.source.len() && self.source[self.pos] == b'/' {
                        self.pos += 1;
                        return;
                    }
                }
                None => {
                    self.pos = self.source.len();
                    return;
                }
            }
        }
    }

    /// Read a single-quoted or double-quoted string literal.
    /// Uses memchr2 to find the closing quote or backslash in bulk.
    #[inline]
    fn read_string_literal(&mut self, start: usize) -> Token {
        let quote = self.source[self.pos];
        self.pos += 1; // skip opening quote

        loop {
            let remaining = &self.source[self.pos..];
            match memchr2(quote, b'\\', remaining) {
                Some(offset) => {
                    self.pos += offset;
                    if self.source[self.pos] == b'\\' {
                        self.pos += 2; // skip escape sequence
                    } else {
                        self.pos += 1; // skip closing quote
                        break;
                    }
                }
                None => {
                    // Unterminated string — consume to end.
                    self.pos = self.source.len();
                    break;
                }
            }
        }

        Token {
            kind: TokenKind::StringLiteral,
            span: Span {
                start: start as u32,
                end: self.pos as u32,
            },
        }
    }

    /// Skip a template literal (`` ` ... ` ``), including nested `${...}` expressions.
    /// Uses memchr for bulk scanning of template body.
    fn skip_template_literal(&mut self) {
        self.pos += 1; // skip opening backtick
        self.skip_template_body();
    }

    /// Scan a template literal body until closing backtick.
    /// Handles `${...}` expressions, escapes, and nested templates.
    fn skip_template_body(&mut self) {
        loop {
            let remaining = &self.source[self.pos..];
            // Search for backtick, backslash, or $ — the three bytes that need handling.
            match memchr::memchr3(b'`', b'\\', b'$', remaining) {
                Some(offset) => {
                    self.pos += offset;
                    match self.source[self.pos] {
                        b'\\' => self.pos += 2,
                        b'`' => {
                            self.pos += 1;
                            return;
                        }
                        b'$' => {
                            if self.pos + 1 < self.source.len() && self.source[self.pos + 1] == b'{'
                            {
                                self.pos += 2;
                                self.skip_template_expression();
                            } else {
                                self.pos += 1;
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                None => {
                    self.pos = self.source.len();
                    return;
                }
            }
        }
    }

    /// Skip a `${...}` template expression, tracking brace depth.
    fn skip_template_expression(&mut self) {
        let mut depth: u32 = 1;
        while self.pos < self.source.len() && depth > 0 {
            match self.source[self.pos] {
                b'{' => {
                    depth += 1;
                    self.pos += 1;
                }
                b'}' => {
                    depth -= 1;
                    self.pos += 1;
                }
                b'`' => {
                    // Nested template literal.
                    self.pos += 1;
                    self.skip_template_body();
                }
                b'\'' | b'"' => {
                    self.skip_string(self.source[self.pos]);
                }
                b'\\' => self.pos += 2,
                b'/' if self.pos + 1 < self.source.len() => match self.source[self.pos + 1] {
                    b'/' => {
                        self.pos += 2;
                        let remaining = &self.source[self.pos..];
                        match memchr(b'\n', remaining) {
                            Some(offset) => self.pos += offset,
                            None => self.pos = self.source.len(),
                        }
                    }
                    b'*' => {
                        self.pos += 2;
                        self.skip_block_comment();
                    }
                    _ => self.pos += 1,
                },
                _ => self.pos += 1,
            }
        }
    }

    /// Skip a string literal (helper for use inside template expression skipping).
    /// Uses memchr2 for bulk scanning.
    fn skip_string(&mut self, quote: u8) {
        self.pos += 1; // skip opening quote
        loop {
            let remaining = &self.source[self.pos..];
            match memchr2(quote, b'\\', remaining) {
                Some(offset) => {
                    self.pos += offset;
                    if self.source[self.pos] == b'\\' {
                        self.pos += 2;
                    } else {
                        self.pos += 1; // closing quote
                        return;
                    }
                }
                None => {
                    self.pos = self.source.len();
                    return;
                }
            }
        }
    }

    /// Skip a regex literal including the body and optional flags.
    fn skip_regex_literal(&mut self) {
        self.pos += 1; // skip opening /
        while self.pos < self.source.len() {
            match self.source[self.pos] {
                b'\\' => self.pos += 2,
                b'[' => {
                    self.pos += 1;
                    while self.pos < self.source.len() {
                        match self.source[self.pos] {
                            b'\\' => self.pos += 2,
                            b']' => {
                                self.pos += 1;
                                break;
                            }
                            _ => self.pos += 1,
                        }
                    }
                }
                b'/' => {
                    self.pos += 1;
                    while self.pos < self.source.len()
                        && matches!(
                            self.source[self.pos],
                            b'g' | b'i' | b'm' | b's' | b'u' | b'y' | b'd' | b'v'
                        )
                    {
                        self.pos += 1;
                    }
                    return;
                }
                _ => self.pos += 1,
            }
        }
    }

    /// Read an identifier or keyword starting at `start`.
    /// Uses length-based dispatch for keyword matching.
    #[inline]
    fn read_identifier(&mut self, start: usize) -> Token {
        self.pos += 1;
        while self.pos < self.source.len() && IDENT_CONT[self.source[self.pos] as usize] {
            self.pos += 1;
        }

        let text = &self.source[start..self.pos];
        let kind = match_keyword(text);

        Token {
            kind,
            span: Span {
                start: start as u32,
                end: self.pos as u32,
            },
        }
    }

    /// Emit a single-character token and advance past it.
    #[inline(always)]
    fn single_char_token(&mut self, kind: TokenKind, start: usize) -> Token {
        self.pos += 1;
        Token {
            kind,
            span: Span {
                start: start as u32,
                end: self.pos as u32,
            },
        }
    }
}

// ── Keyword matching ─────────────────────────────────────────────────────────

/// Match an identifier's bytes against known keywords using length-first
/// dispatch, following OXC's approach. Most identifiers are NOT keywords,
/// so early rejection by length is critical.
#[inline]
fn match_keyword(text: &[u8]) -> TokenKind {
    match text.len() {
        2 => match text {
            b"as" => TokenKind::As,
            _ => TokenKind::Ident,
        },
        3 => match text {
            b"let" => TokenKind::Let,
            b"var" => TokenKind::Var,
            _ => TokenKind::Ident,
        },
        4 => match text {
            b"from" => TokenKind::From,
            b"type" => TokenKind::Type,
            b"enum" => TokenKind::Enum,
            _ => TokenKind::Ident,
        },
        5 => match text {
            b"class" => TokenKind::Class,
            b"const" => TokenKind::Const,
            _ => TokenKind::Ident,
        },
        6 => match text {
            b"import" => TokenKind::Import,
            b"export" => TokenKind::Export,
            _ => TokenKind::Ident,
        },
        7 => match text {
            b"default" => TokenKind::Default,
            _ => TokenKind::Ident,
        },
        8 => match text {
            b"function" => TokenKind::Function,
            _ => TokenKind::Ident,
        },
        9 => match text {
            b"interface" => TokenKind::Interface,
            _ => TokenKind::Ident,
        },
        _ => TokenKind::Ident,
    }
}

/// Returns `true` if a token of this kind can end an expression.
///
/// Used for regex/division disambiguation: `/` after an expression-ending
/// token is division; otherwise it starts a regex literal.
#[inline]
fn is_expression_end(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::RParen | TokenKind::RBrace | TokenKind::Ident | TokenKind::StringLiteral
    )
}
