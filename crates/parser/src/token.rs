//! Token types and lexer for the lightweight TypeScript import/export parser.
//!
//! The lexer tokenises TypeScript/TSX source into a minimal token stream
//! sufficient to parse static import and export statements. It tracks brace
//! depth to support skipping non-import/export code and finding the next
//! top-level `import` or `export` keyword.
//!
//! Performance-critical paths use `memchr` for bulk scanning and lookup tables
//! for character classification, following OXC's design principles.

use memchr::{memchr, memchr3};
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
            return tok;
        }
        self.read_token()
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

        Token {
            kind: TokenKind::EOF,
            span: Span {
                start: self.pos as u32,
                end: self.pos as u32,
            },
        }
    }

    /// Handle `/` during skip mode: line comment, block comment, regex
    /// literal, or a lone slash (division, JSX closing tag).
    ///
    /// A regex literal must be skipped as one unit. Its body can hold a quote
    /// or a backtick, and the scanner would otherwise read that byte as the
    /// start of a string or of a template literal and lose every later
    /// statement.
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
                _ => self.skip_regex_or_slash(),
            }
        } else {
            self.pos += 1;
        }
    }

    /// Skip a regex literal that starts at the current `/`, or only the slash
    /// when the slash is a division operator or a part of a JSX tag.
    fn skip_regex_or_slash(&mut self) {
        let start = self.pos;
        if !(self.slash_starts_regex(start) && self.skip_regex_literal()) {
            self.pos = start + 1;
        }
    }

    /// Decide from the bytes before the `/` at `slash` if a regex literal can
    /// start there.
    ///
    /// A regex literal starts where an expression is expected: at the start
    /// of the source, after an operator or an opening bracket, and after a
    /// keyword such as `return`. After a value (identifier, number, string,
    /// closing bracket, TypeScript non-null assertion `!`) the slash is a
    /// division operator. After `<` the slash belongs to a JSX closing tag,
    /// and after a `>` that is not part of `=>` it is JSX text.
    fn slash_starts_regex(&self, slash: usize) -> bool {
        let src = self.source;
        let mut end = slash;
        loop {
            let mut crossed_line = false;
            while end > 0 && WHITESPACE[src[end - 1] as usize] {
                crossed_line |= src[end - 1] == b'\n';
                end -= 1;
            }
            if end >= 2 && src[end - 1] == b'/' && src[end - 2] == b'*' {
                match memchr::memmem::rfind(&src[..end - 2], b"/*") {
                    Some(open) => end = open,
                    None => return false,
                }
            } else {
                match crossed_line.then(|| line_comment_start(src, end)).flatten() {
                    Some(comment) => end = comment,
                    None => break,
                }
            }
        }
        if end == 0 {
            return true;
        }
        let prev = src[end - 1];
        if IDENT_CONT[prev as usize] || prev >= 0x80 {
            return ends_with_regex_prefix_keyword(src, end);
        }
        match prev {
            b'!' => !is_non_null_assertion(src, end - 1),
            b')' | b']' | b'}' | b'"' | b'\'' | b'`' | b'<' | b'/' | b'.' => false,
            b'>' => end >= 2 && src[end - 2] == b'=',
            b'+' | b'-' => !(end >= 2 && src[end - 2] == prev),
            _ => true,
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
                    self.skip_regex_or_slash();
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
            let remaining = self.source.get(self.pos..).unwrap_or_default();
            match memchr3(quote, b'\\', b'\n', remaining) {
                Some(offset) => {
                    self.pos += offset;
                    match self.source[self.pos] {
                        b'\\' => self.pos += 2, // skip escape sequence
                        b'\n' => break,
                        _ => {
                            self.pos += 1; // skip closing quote
                            break;
                        }
                    }
                }
                None => {
                    // Unterminated string — consume to end.
                    self.pos = self.source.len();
                    break;
                }
            }
        }
        self.pos = self.pos.min(self.source.len());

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
                b'/' => self.skip_slash_in_skip_mode(self.source.len()),
                _ => self.pos += 1,
            }
        }
    }

    /// Skip a string literal during skip mode.
    ///
    /// A quoted string cannot continue on the next line without a backslash.
    /// A quote with no closing quote on its line is thus not a string start
    /// (for example an apostrophe in JSX text), and only the quote is skipped.
    fn skip_string(&mut self, quote: u8) {
        let start = self.pos;
        self.pos += 1; // skip opening quote
        loop {
            let remaining = self.source.get(self.pos..).unwrap_or_default();
            match memchr3(quote, b'\\', b'\n', remaining) {
                Some(offset) => {
                    self.pos += offset;
                    match self.source[self.pos] {
                        b'\\' => self.pos += 2,
                        b'\n' => break,
                        _ => {
                            self.pos += 1; // closing quote
                            return;
                        }
                    }
                }
                None => break,
            }
        }
        self.pos = start + 1;
    }

    /// Skip a regex literal including the body and optional flags.
    ///
    /// Returns `false` when the line ends before the closing `/`: a regex
    /// literal cannot continue on the next line, so the slash did not start
    /// one. The position is then unspecified and the caller must reset it.
    fn skip_regex_literal(&mut self) -> bool {
        let len = self.source.len();
        self.pos += 1; // skip opening /
        let mut in_class = false;
        while self.pos < len {
            match self.source[self.pos] {
                b'\n' => return false,
                b'\\' => self.pos += 2,
                b'[' => {
                    in_class = true;
                    self.pos += 1;
                }
                b']' => {
                    in_class = false;
                    self.pos += 1;
                }
                b'/' if !in_class => {
                    self.pos += 1;
                    while self.pos < len && self.source[self.pos].is_ascii_alphabetic() {
                        self.pos += 1;
                    }
                    return true;
                }
                _ => self.pos += 1,
            }
        }
        false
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

/// Finds the start of a `//` comment on the line that ends at `end`.
///
/// Quoted strings on the line are stepped over, so a `//` inside a string
/// (for example in a URL) is not a comment start.
fn line_comment_start(src: &[u8], end: usize) -> Option<usize> {
    let line_start = memchr::memrchr(b'\n', &src[..end]).map_or(0, |newline| newline + 1);
    let mut pos = line_start;
    while pos < end {
        match src[pos] {
            quote @ (b'"' | b'\'' | b'`') => {
                let mut close = pos + 1;
                while close < end && src[close] != quote {
                    close += if src[close] == b'\\' { 2 } else { 1 };
                }
                pos = if close < end { close + 1 } else { pos + 1 };
            }
            b'/' if pos + 1 < end && src[pos + 1] == b'/' => return Some(pos),
            _ => pos += 1,
        }
    }
    None
}

fn ends_with_regex_prefix_keyword(src: &[u8], end: usize) -> bool {
    let start = word_start(src, end);
    let word = &src[start..end];
    let after_member_access = start > 0 && src[start - 1] == b'.';
    if after_member_access || !is_regex_prefix_keyword(word) {
        return false;
    }
    word != b"of" || follows_loop_binding(src, start)
}

fn word_start(src: &[u8], end: usize) -> usize {
    let mut start = end;
    while start > 0 && IDENT_CONT[src[start - 1] as usize] {
        start -= 1;
    }
    start
}

fn follows_loop_binding(src: &[u8], of_start: usize) -> bool {
    let mut end = of_start;
    while end > 0 && WHITESPACE[src[end - 1] as usize] {
        end -= 1;
    }
    match end.checked_sub(1).map(|last| src[last]) {
        Some(b']' | b'}') => true,
        Some(last) if IDENT_CONT[last as usize] || last >= 0x80 => {
            !is_regex_prefix_keyword(&src[word_start(src, end)..end])
        }
        _ => false,
    }
}

fn is_non_null_assertion(src: &[u8], bang: usize) -> bool {
    match bang.checked_sub(1).map(|last| src[last]) {
        Some(b')' | b']') => true,
        Some(last) if IDENT_CONT[last as usize] || last >= 0x80 => {
            !is_regex_prefix_keyword(&src[word_start(src, bang)..bang])
        }
        _ => false,
    }
}

/// Returns `true` for a keyword after which an expression, and thus a regex
/// literal, can start.
///
/// Used for regex/division disambiguation: `/` after any other identifier or
/// after a number is division.
#[inline]
fn is_regex_prefix_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"return"
            | b"typeof"
            | b"case"
            | b"in"
            | b"of"
            | b"do"
            | b"else"
            | b"void"
            | b"delete"
            | b"throw"
            | b"new"
            | b"instanceof"
            | b"yield"
            | b"await"
    )
}
