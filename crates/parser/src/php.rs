//! PHP source file parser with internal lexer infrastructure.
//!
//! `PhpParser` implements [`LanguageParser`] for `.php` files. This module
//! provides a hand-written byte-level lexer that:
//!
//! - Skips HTML preambles and finds the first `<?php` or `<?` open tag
//! - Correctly handles all PHP comment forms (`//`, `#`, `/* */`)
//! - Skips string literals (single-quoted, double-quoted, heredoc, nowdoc)
//! - Skips PHP 8+ attributes (`#[...]`)
//! - Tracks brace nesting depth
//! - Extracts `namespace` declarations (stored as the `"php.namespace"` annotation)
//! - Extracts depth-0 `use` statements as [`ImportRecord`]s, including:
//!   - Plain `use App\Foo;`
//!   - Aliased `use App\Foo as F;` (alias is ignored, specifier is the original FQN)
//!   - `use function` and `use const` variants
//!   - Grouped `use App\{Foo, Bar};` (expanded with the common prefix)
//!   - Leading backslash stripped: `use \App\Foo;` → specifier `"App\Foo"`
//! - Extracts depth >= 1 `use` statements (trait uses) as [`ImportRecord`]s:
//!   - Short names already imported at depth 0 are skipped (no duplicate edge)
//!   - Unimported short names are qualified with the current namespace
//!   - Fully-qualified references (leading `\`) are stripped and emitted as-is
//!   - Comma-separated lists produce one `ImportRecord` per trait
//!   - Conflict-resolution blocks `{ ... }` after the trait list are consumed

use std::collections::HashSet;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::Language;
use soll_core::path::RootRelativePath;
use soll_core::{Annotations, DiagnosticBag, FileId, Interner, ModuleSpecifier, Span};

use crate::traits::LanguageParser;
use crate::types::{ImportRecord, ParsedFile};

/// The languages handled by `PhpParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation on every call.
static PHP_LANGUAGES: &[Language] = &[Language::Php];

/// Typed annotation key for the PHP namespace declaration.
///
/// The value is a `String` containing the declared namespace (e.g. `"App\\Models"`)
/// or an empty string when the file uses the global namespace (no `namespace`
/// declaration). Always set by the PHP parser.
pub const PHP_NAMESPACE: AnnotationKey<String> =
    AnnotationKey::new("php.namespace", TypeTag::String);

/// The built-in PHP parser.
///
/// Uses a hand-written lexer to scan `.php` source files. The lexer extracts
/// `namespace` declarations and `use` statements in a single forward pass
/// without building a parse tree.
///
/// The lexer handles:
/// - `<?php` and `<?` open tags (HTML before the tag is skipped)
/// - `//` and `#` line comments (skipped to end-of-line)
/// - `/* */` block comments (skipped to closing `*/`)
/// - `#[…]` PHP 8+ attributes (skipped to matching `]`, respecting nesting)
/// - `'single-quoted'` strings (only `\'` and `\\` are escape sequences)
/// - `"double-quoted"` strings (full `\x` escape handling)
/// - `<<<IDENT` heredoc and `<<<'IDENT'` nowdoc (skipped to closing `IDENT`)
/// - `{` and `}` brace tracking (increment/decrement `brace_depth`)
/// - Depth-0 `use` → class/function/constant imports
/// - Depth >= 1 `use` → trait uses, qualified with namespace unless already imported
#[derive(Debug)]
pub struct PhpParser;

impl PhpParser {
    /// Creates a new `PhpParser`.
    ///
    /// The parser is stateless; creating multiple instances is cheap and safe.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PhpParser {
    /// Creates a default `PhpParser`.
    ///
    /// Equivalent to [`PhpParser::new`]; provided so the struct satisfies the
    /// `Default` bound required by some container types.
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageParser for PhpParser {
    fn languages(&self) -> &[Language] {
        PHP_LANGUAGES
    }

    /// Parses PHP source and returns a [`ParsedFile`] with namespace annotation
    /// and use-statement imports.
    ///
    /// The `"php.namespace"` annotation is always set: to the declared namespace
    /// (e.g. `"App\\Models"`) when present, or to the empty string when absent
    /// (indicating the global namespace).
    ///
    /// Each depth-0 `use` statement produces one or more [`ImportRecord`]s.
    /// Each depth >= 1 `use` (trait use) also produces [`ImportRecord`]s, subject
    /// to deduplication against depth-0 imports and namespace qualification.
    /// Exports and dynamic imports are never produced for PHP files.
    fn parse(
        &self,
        source: &str,
        _path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let mut lexer = PhpLexer::new(source.as_bytes());
        lexer.run();

        let mut annotations = Annotations::new();
        annotations.set(&PHP_NAMESPACE, &lexer.current_namespace);

        let imports = lexer
            .collected_specifiers
            .into_iter()
            .map(|(spec, span)| {
                let interned = ModuleSpecifier::new(interner.intern(&spec));
                ImportRecord {
                    all_specifiers_type: false,
                    specifier: interned,
                    names: Vec::new(),
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: false,
                    is_dynamic: false,
                    span,
                }
            })
            .collect();

        ParsedFile {
            file_id,
            imports,
            exports: Vec::new(),
            annotations,
        }
    }
}

// ── Internal lexer ────────────────────────────────────────────────────────────

/// Internal byte-level PHP lexer.
///
/// Scans PHP source bytes in a single forward pass, tracking brace depth and
/// correctly skipping all non-code regions (comments, strings, heredocs,
/// attributes). Collects `namespace` declarations, depth-0 `use` specifiers,
/// and depth >= 1 trait-use specifiers so the caller can assemble a `ParsedFile`
/// without a second pass.
struct PhpLexer<'a> {
    /// The raw source bytes being scanned.
    source: &'a [u8],
    /// Current byte position within `source`.
    pos: usize,
    /// Current syntactic brace nesting depth.
    ///
    /// Incremented on `{`, decremented on `}` (saturates at zero to avoid
    /// underflow on malformed input). Depth-0 `use` statements are class/function
    /// imports; depth >= 1 `use` statements are trait uses.
    brace_depth: u32,
    /// Whether the last non-whitespace, non-comment token was a statement
    /// boundary (`;`, `{`, or `}`).
    ///
    /// The `use` keyword is only recognised after a statement boundary to
    /// avoid false positives inside identifiers like `$refuse`.
    after_statement_boundary: bool,
    /// The declared PHP namespace for the file.
    ///
    /// Empty string means the global namespace (no `namespace` declaration).
    current_namespace: String,
    /// Collected (specifier, span) pairs from all `use` statements.
    ///
    /// Depth-0 specifiers are the original FQNs. Depth >= 1 specifiers are
    /// either the stripped FQN (leading `\` removed) or `{namespace}\{short_name}`.
    collected_specifiers: Vec<(String, Span)>,
    /// Short names of all depth-0 `use` imports.
    ///
    /// Used at depth >= 1 to skip trait uses that were already imported at
    /// the file level, preventing duplicate `ImportRecord`s for the same class.
    /// For example, `use App\Traits\HasUuid;` adds `"HasUuid"` to this set.
    top_level_short_names: HashSet<String>,
}

impl<'a> PhpLexer<'a> {
    /// Creates a new `PhpLexer` positioned at the start of `source`.
    fn new(source: &'a [u8]) -> Self {
        Self {
            source,
            pos: 0,
            brace_depth: 0,
            // At the very start of PHP code we treat position as after a
            // statement boundary so that a `use` immediately after `<?php`
            // is recognised.
            after_statement_boundary: true,
            current_namespace: String::new(),
            collected_specifiers: Vec::new(),
            top_level_short_names: HashSet::new(),
        }
    }

    /// Returns the byte at `pos + offset`, or `None` if out of bounds.
    #[inline]
    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.source.get(self.pos + offset).copied()
    }

    /// Returns the byte at the current position without advancing.
    #[inline]
    fn current(&self) -> Option<u8> {
        self.source.get(self.pos).copied()
    }

    /// Advances `pos` by one byte.
    #[inline]
    fn advance(&mut self) {
        self.pos += 1;
    }

    /// Returns `true` when `pos` has reached or passed the end of `source`.
    #[inline]
    fn is_at_end(&self) -> bool {
        self.pos >= self.source.len()
    }

    /// Runs the lexer to exhaustion, collecting namespace and use-statement data.
    fn run(&mut self) {
        // PHP source may begin with a HTML preamble. Advance to the first
        // `<?php` or `<?` open tag before entering the main scan loop.
        if !self.skip_to_open_tag() {
            // No open tag found — treat the whole file as non-PHP.
            return;
        }

        // Main scan loop: process tokens one at a time.
        while !self.is_at_end() {
            match self.current() {
                Some(b'/') => {
                    if self.peek_at(1) == Some(b'/') {
                        self.skip_line_comment();
                        // Comments are transparent to statement boundary tracking.
                    } else if self.peek_at(1) == Some(b'*') {
                        self.skip_block_comment();
                        // Comments are transparent to statement boundary tracking.
                    } else {
                        self.after_statement_boundary = false;
                        self.advance();
                    }
                }
                Some(b'#') => {
                    if self.peek_at(1) == Some(b'[') {
                        // PHP 8+ attribute: #[...] — NOT a line comment.
                        self.skip_attribute();
                        // Attributes are transparent to statement boundary tracking.
                    } else {
                        self.skip_hash_comment();
                        // Comments are transparent to statement boundary tracking.
                    }
                }
                Some(b'\'') => {
                    self.skip_single_quoted_string();
                    self.after_statement_boundary = false;
                }
                Some(b'"') => {
                    self.skip_double_quoted_string();
                    self.after_statement_boundary = false;
                }
                Some(b'<') => {
                    // Check for heredoc/nowdoc: <<<
                    if self.peek_at(1) == Some(b'<') && self.peek_at(2) == Some(b'<') {
                        self.skip_heredoc_or_nowdoc();
                        self.after_statement_boundary = false;
                    } else {
                        self.after_statement_boundary = false;
                        self.advance();
                    }
                }
                Some(b'{') => {
                    self.brace_depth = self.brace_depth.saturating_add(1);
                    self.after_statement_boundary = true;
                    self.advance();
                }
                Some(b'}') => {
                    self.brace_depth = self.brace_depth.saturating_sub(1);
                    self.after_statement_boundary = true;
                    self.advance();
                }
                Some(b';') => {
                    self.after_statement_boundary = true;
                    self.advance();
                }
                Some(b'?') => {
                    // PHP close tag `?>` — skip back to HTML mode, then look
                    // for the next open tag.
                    if self.peek_at(1) == Some(b'>') {
                        self.pos += 2; // consume `?>`
                        if !self.skip_to_open_tag() {
                            return; // no more PHP blocks
                        }
                        self.after_statement_boundary = true;
                    } else {
                        self.after_statement_boundary = false;
                        self.advance();
                    }
                }
                // Whitespace is transparent — don't clear the boundary flag.
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => {
                    self.advance();
                }
                Some(b'n') => {
                    // Possible `namespace` keyword.
                    if self.after_statement_boundary
                        && self.brace_depth == 0
                        && self.matches_keyword_at(b"namespace")
                    {
                        self.try_read_namespace();
                        // after_statement_boundary stays true — namespace itself
                        // ends with `;` which is consumed inside try_read_namespace.
                    } else {
                        self.after_statement_boundary = false;
                        self.skip_identifier_chars();
                    }
                }
                Some(b'u') => {
                    // Possible `use` keyword.
                    if self.after_statement_boundary && self.matches_keyword_at(b"use") {
                        if self.brace_depth == 0 {
                            self.try_read_use();
                        } else {
                            self.try_read_trait_use();
                        }
                        // after_statement_boundary stays true — use ends with `;`
                        // consumed inside try_read_use / try_read_trait_use.
                    } else {
                        self.after_statement_boundary = false;
                        self.skip_identifier_chars();
                    }
                }
                // Any other identifier-start character resets the boundary.
                Some(b) if b.is_ascii_alphabetic() || b == b'_' || b == b'$' => {
                    self.after_statement_boundary = false;
                    self.skip_identifier_chars();
                }
                Some(_) => {
                    self.after_statement_boundary = false;
                    self.advance();
                }
                None => break,
            }
        }
    }

    /// Returns `true` if `keyword` matches the bytes at the current position
    /// AND is not immediately followed by an identifier-continue character.
    ///
    /// Does not advance `pos`.
    fn matches_keyword_at(&self, keyword: &[u8]) -> bool {
        let end = self.pos + keyword.len();
        if end > self.source.len() {
            return false;
        }
        if &self.source[self.pos..end] != keyword {
            return false;
        }
        // The keyword must end at a non-identifier-continue byte (or end-of-input).
        match self.source.get(end) {
            None => true,
            Some(&b) => !b.is_ascii_alphanumeric() && b != b'_',
        }
    }

    /// Skips identifier characters (alphanumeric + `_`) starting at `pos`.
    ///
    /// Used to advance past identifiers that are NOT keywords we care about.
    fn skip_identifier_chars(&mut self) {
        self.advance(); // consume the first character (already checked)
        while let Some(b) = self.current() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.advance();
            } else {
                break;
            }
        }
    }

    /// Reads a `namespace` declaration from the current position.
    ///
    /// Called when `pos` points at the `n` of `namespace` and the keyword has
    /// been confirmed by `matches_keyword_at`. Advances past `namespace`,
    /// reads the qualified name up to `;` or `{`, and stores it in
    /// `current_namespace`.
    fn try_read_namespace(&mut self) {
        // Consume `namespace`
        self.pos += b"namespace".len();
        self.skip_whitespace();

        // Read the qualified name (word chars + backslash).
        let name = self.read_qualified_name();
        self.current_namespace = name;

        // Skip to the statement end (`;`) or opening brace (`{`).
        // We don't advance past `{` here — the main loop handles brace depth.
        self.skip_whitespace();
        // After reading the namespace name, pos is at `;` or `{` or end.
        // The main loop will handle the brace/semicolon and update depth/boundary.
    }

    /// Reads a depth-0 `use` statement from the current position.
    ///
    /// Called when `pos` points at the `u` of `use` and the keyword has been
    /// confirmed. Advances past the entire use statement (up to and including
    /// the closing `;`) and pushes collected specifiers into
    /// `collected_specifiers`. Also records the short name (last `\`-separated
    /// segment) of each specifier into `top_level_short_names` so that
    /// depth >= 1 trait uses can skip already-imported names.
    fn try_read_use(&mut self) {
        // Consume `use`
        self.pos += b"use".len();
        self.skip_whitespace();

        // Optionally consume `function` or `const` sub-keywords.
        if self.matches_keyword_at(b"function") {
            self.pos += b"function".len();
            self.skip_whitespace();
        } else if self.matches_keyword_at(b"const") {
            self.pos += b"const".len();
            self.skip_whitespace();
        }

        // Strip optional leading backslash from the first component.
        if self.current() == Some(b'\\') {
            self.advance();
        }

        // Read the common prefix (qualified name up to `{`, `as`, `,`, or `;`).
        let prefix = self.read_qualified_name();

        self.skip_whitespace();

        match self.current() {
            Some(b'{') => {
                // Grouped use: `use Prefix\{A, B as C};`
                self.advance(); // consume `{`
                self.skip_whitespace();

                // Make sure prefix ends with `\` for concatenation.
                let prefix_sep = if prefix.ends_with('\\') {
                    prefix
                } else {
                    format!("{}\\", prefix)
                };

                loop {
                    self.skip_whitespace();
                    if self.is_at_end() || self.current() == Some(b'}') {
                        break;
                    }

                    // Strip optional leading backslash on each item.
                    if self.current() == Some(b'\\') {
                        self.advance();
                    }

                    let item = self.read_qualified_name();
                    if !item.is_empty() {
                        let full = format!("{}{}", prefix_sep, item);
                        self.record_depth0_specifier(full);
                    }

                    self.skip_whitespace();

                    // Optionally consume `as Alias`.
                    if self.matches_keyword_at(b"as") {
                        self.pos += b"as".len();
                        self.skip_whitespace();
                        // Skip the alias identifier.
                        while let Some(b) = self.current() {
                            if b.is_ascii_alphanumeric() || b == b'_' {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        self.skip_whitespace();
                    }

                    match self.current() {
                        Some(b',') => {
                            self.advance(); // consume `,`
                        }
                        Some(b'}') => break,
                        _ => break, // malformed — bail out
                    }
                }

                // Consume closing `}`.
                if self.current() == Some(b'}') {
                    self.advance();
                }

                // Consume trailing `;`.
                self.skip_whitespace();
                if self.current() == Some(b';') {
                    self.advance();
                }
            }
            Some(b';') => {
                // Simple use: `use Prefix\Name;`
                if !prefix.is_empty() {
                    self.record_depth0_specifier(prefix);
                }
                self.advance(); // consume `;`
            }
            Some(b'a') if self.matches_keyword_at(b"as") => {
                // Aliased use: `use Prefix\Name as Alias;`
                // The alias is ignored — we only record the original specifier.
                if !prefix.is_empty() {
                    self.record_depth0_specifier(prefix);
                }
                self.pos += b"as".len();
                self.skip_whitespace();
                // Skip alias identifier.
                while let Some(b) = self.current() {
                    if b.is_ascii_alphanumeric() || b == b'_' {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.skip_whitespace();
                if self.current() == Some(b';') {
                    self.advance(); // consume `;`
                }
            }
            _ => {
                // Malformed or unexpected — record whatever we have and stop.
                if !prefix.is_empty() {
                    self.record_depth0_specifier(prefix);
                }
            }
        }

        // The `;` was consumed above, so we mark the statement boundary ourselves.
        self.after_statement_boundary = true;
    }

    /// Records a depth-0 specifier in `collected_specifiers` and adds its short
    /// name to `top_level_short_names`.
    ///
    /// The short name is the last `\`-separated segment of `specifier`, used by
    /// the depth >= 1 trait-use handler to detect already-imported names.
    fn record_depth0_specifier(&mut self, specifier: String) {
        let short = short_name(&specifier).to_owned();
        self.top_level_short_names.insert(short);
        self.collected_specifiers
            .push((specifier, Span { start: 0, end: 0 }));
    }

    /// Reads a depth >= 1 `use` statement (trait use) from the current position.
    ///
    /// Called when `pos` points at the `u` of `use` and `brace_depth >= 1`.
    /// Parses a comma-separated list of trait names terminated by `;` or `{`.
    ///
    /// For each trait name:
    /// 1. If it starts with `\` → strip the leading `\`, emit the remainder as-is.
    /// 2. If its short name is in `top_level_short_names` → skip (already imported).
    /// 3. Otherwise → emit `{current_namespace}\{short_name}`, or just `{short_name}`
    ///    when `current_namespace` is empty (global namespace).
    ///
    /// If a `{` is encountered after the trait list (conflict-resolution block),
    /// the block is consumed by advancing to the matching `}` before returning.
    fn try_read_trait_use(&mut self) {
        // Consume `use`
        self.pos += b"use".len();
        self.skip_whitespace();

        // Parse comma-separated trait names.
        loop {
            self.skip_whitespace();

            if self.is_at_end() {
                break;
            }

            // Check for termination tokens before attempting to read a name.
            match self.current() {
                Some(b';') => {
                    self.advance(); // consume `;`
                    break;
                }
                Some(b'{') => {
                    // Conflict-resolution block: skip it, then stop.
                    self.skip_conflict_resolution_block();
                    break;
                }
                _ => {}
            }

            // Determine whether this is a fully-qualified name (leading `\`).
            let is_fqn = self.current() == Some(b'\\');
            if is_fqn {
                self.advance(); // consume leading `\`
            }

            let name = self.read_qualified_name();

            if !name.is_empty() {
                if is_fqn {
                    // Fully-qualified: strip the leading `\` (already done) and
                    // emit as-is regardless of top_level_short_names.
                    self.collected_specifiers
                        .push((name, Span { start: 0, end: 0 }));
                } else {
                    // Short or partially-qualified name: check against depth-0 imports.
                    let sn = short_name(&name);
                    if !self.top_level_short_names.contains(sn) {
                        let spec = qualify(&self.current_namespace, sn);
                        self.collected_specifiers
                            .push((spec, Span { start: 0, end: 0 }));
                    }
                    // If already imported → skip silently.
                }
            }

            self.skip_whitespace();

            // After a trait name, expect `,`, `;`, or `{`.
            match self.current() {
                Some(b',') => {
                    self.advance(); // consume `,` and continue loop
                }
                Some(b';') => {
                    self.advance(); // consume `;` and stop
                    break;
                }
                Some(b'{') => {
                    self.skip_conflict_resolution_block();
                    break;
                }
                _ => break, // unexpected or EOF — bail out
            }
        }

        self.after_statement_boundary = true;
    }

    /// Skips a conflict-resolution block `{ ... }`.
    ///
    /// Called when `pos` points at the `{` that opens the block. Advances past
    /// the matching `}`. Handles arbitrary nesting (though real PHP conflict
    /// blocks never nest) and gracefully reaches end-of-input on malformed input.
    fn skip_conflict_resolution_block(&mut self) {
        // Consume opening `{`.
        self.advance();
        let mut depth: u32 = 1;
        while !self.is_at_end() && depth > 0 {
            match self.current() {
                Some(b'{') => {
                    depth = depth.saturating_add(1);
                    self.advance();
                }
                Some(b'}') => {
                    depth = depth.saturating_sub(1);
                    self.advance();
                }
                _ => {
                    self.advance();
                }
            }
        }
        // After the block, the enclosing `}` is NOT consumed here — the caller
        // (main loop) handles the outer brace depth change for the class body.
    }

    /// Reads a PHP qualified name (components separated by `\`) and returns it
    /// as a `String` using `\` as the separator.
    ///
    /// Stops at any byte that is not alphanumeric, `_`, or `\`. Does not
    /// advance past the stopping byte.
    fn read_qualified_name(&mut self) -> String {
        let mut name = String::new();
        loop {
            // Read one identifier component.
            let start_len = name.len();
            while let Some(b) = self.current() {
                if b.is_ascii_alphanumeric() || b == b'_' {
                    name.push(b as char);
                    self.advance();
                } else {
                    break;
                }
            }
            // If we consumed nothing, stop.
            if name.len() == start_len {
                break;
            }
            // If the next byte is `\`, consume it and continue.
            if self.current() == Some(b'\\') {
                name.push('\\');
                self.advance();
            } else {
                break;
            }
        }
        // Trim a trailing `\` that was appended but not followed by more components.
        if name.ends_with('\\') {
            name.pop();
        }
        name
    }

    /// Skips ASCII whitespace (space, tab, carriage return, newline).
    fn skip_whitespace(&mut self) {
        while let Some(b) = self.current() {
            if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' {
                self.advance();
            } else {
                break;
            }
        }
    }

    /// Scans forward until a PHP open tag (`<?php` or `<?`) is found.
    ///
    /// Returns `true` if an open tag was found and `pos` is positioned just
    /// after the tag (i.e. at the first byte of PHP code). Returns `false` if
    /// the end of input is reached without finding a tag.
    fn skip_to_open_tag(&mut self) -> bool {
        while !self.is_at_end() {
            // Look for `<`
            if self.current() != Some(b'<') {
                self.advance();
                continue;
            }

            // We're at `<`. Check for `<?`.
            if self.peek_at(1) != Some(b'?') {
                self.advance();
                continue;
            }

            // We have `<?`. Check whether this is `<?php` (long form).
            let after_question = self.pos + 2;
            let is_long = self
                .source
                .get(after_question..after_question + 3)
                .is_some_and(|s| {
                    s.eq_ignore_ascii_case(b"php")
                        && self
                            .source
                            .get(after_question + 3)
                            .is_none_or(|&b| !b.is_ascii_alphanumeric() && b != b'_')
                });

            if is_long {
                // Advance past `<?php`
                self.pos = after_question + 3;
            } else {
                // Short form `<?` — but NOT `<?xml` (skip to avoid treating
                // XML processing instructions as PHP).
                let is_xml = self
                    .source
                    .get(after_question..after_question + 3)
                    .is_some_and(|s| s.eq_ignore_ascii_case(b"xml"));
                if is_xml {
                    self.advance();
                    continue;
                }
                self.pos = after_question; // position after `<?`
            }

            return true;
        }
        false
    }

    /// Skips a `//` line comment, advancing past the newline.
    ///
    /// Called when `pos` points at the first `/` of `//`. Advances until a
    /// newline (`\n`) or end-of-input.
    fn skip_line_comment(&mut self) {
        // Consume `//`
        self.pos += 2;
        while let Some(b) = self.current() {
            self.advance();
            if b == b'\n' {
                break;
            }
        }
    }

    /// Skips a `#` line comment (Perl-style), advancing past the newline.
    ///
    /// Called when `pos` points at `#` and the next byte is NOT `[` (which
    /// would make it a PHP 8+ attribute). Advances until a newline or
    /// end-of-input.
    fn skip_hash_comment(&mut self) {
        self.advance(); // consume `#`
        while let Some(b) = self.current() {
            self.advance();
            if b == b'\n' {
                break;
            }
        }
    }

    /// Skips a `/* */` block comment.
    ///
    /// Called when `pos` points at the first `/` of `/*`. Advances until `*/`
    /// is found or end-of-input (gracefully handles unclosed comments).
    fn skip_block_comment(&mut self) {
        // Consume `/*`
        self.pos += 2;
        while !self.is_at_end() {
            if self.current() == Some(b'*') && self.peek_at(1) == Some(b'/') {
                self.pos += 2; // consume `*/`
                return;
            }
            self.advance();
        }
        // Unclosed comment — lexer gracefully reaches end-of-input.
    }

    /// Skips a PHP 8+ attribute `#[...]`, handling nested brackets.
    ///
    /// Called when `pos` points at `#` and the next byte is `[`. Advances past
    /// the closing `]`, tracking nested bracket depth so that attributes like
    /// `#[Route(['GET'])]` are handled correctly.
    fn skip_attribute(&mut self) {
        // Consume `#[`
        self.pos += 2;
        let mut depth: u32 = 1;
        while !self.is_at_end() && depth > 0 {
            match self.current() {
                Some(b'[') => {
                    depth = depth.saturating_add(1);
                    self.advance();
                }
                Some(b']') => {
                    depth = depth.saturating_sub(1);
                    self.advance();
                }
                Some(b'\'') => self.skip_single_quoted_string(),
                Some(b'"') => self.skip_double_quoted_string(),
                _ => self.advance(),
            }
        }
    }

    /// Skips a single-quoted string `'...'`.
    ///
    /// Called when `pos` points at the opening `'`. The only escape sequences
    /// recognised inside single-quoted strings are `\'` and `\\`; all other
    /// backslashes are treated as literal.
    fn skip_single_quoted_string(&mut self) {
        self.advance(); // consume opening `'`
        while let Some(b) = self.current() {
            if b == b'\\' {
                // `\'` or `\\` — consume both bytes and continue.
                self.advance();
                if !self.is_at_end() {
                    self.advance();
                }
            } else if b == b'\'' {
                self.advance(); // consume closing `'`
                return;
            } else {
                self.advance();
            }
        }
        // Unclosed string — gracefully reaches end-of-input.
    }

    /// Skips a double-quoted string `"..."`.
    ///
    /// Called when `pos` points at the opening `"`. Handles any `\x` escape
    /// sequence by consuming two bytes (the backslash and the escaped character).
    fn skip_double_quoted_string(&mut self) {
        self.advance(); // consume opening `"`
        while let Some(b) = self.current() {
            if b == b'\\' {
                // Any `\x` escape — consume both bytes.
                self.advance();
                if !self.is_at_end() {
                    self.advance();
                }
            } else if b == b'"' {
                self.advance(); // consume closing `"`
                return;
            } else {
                self.advance();
            }
        }
        // Unclosed string — gracefully reaches end-of-input.
    }

    /// Skips a heredoc (`<<<IDENT`) or nowdoc (`<<<'IDENT'`) literal.
    ///
    /// Called when `pos` points at the first `<` of `<<<`. Reads the identifier
    /// label from the opening line, then scans subsequent lines looking for a
    /// line that begins with that label (optionally followed by `;`). The entire
    /// block including the closing label line is consumed.
    ///
    /// Gracefully handles:
    /// - Nowdoc: opening label is `<<<'IDENT'` (quotes stripped for comparison)
    /// - Missing closing label (malformed input) — reaches end-of-input safely
    fn skip_heredoc_or_nowdoc(&mut self) {
        // Consume `<<<`
        self.pos += 3;

        // Determine whether this is a nowdoc (quoted label).
        let is_nowdoc = self.current() == Some(b'\'');
        if is_nowdoc {
            self.advance(); // consume opening `'`
        } else if self.current() == Some(b'"') {
            // `<<<"IDENT"` — double-quoted heredoc label (treat as heredoc).
            self.advance();
        }

        // Read the label identifier.
        let label_start = self.pos;
        while let Some(b) = self.current() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.advance();
            } else {
                break;
            }
        }
        let label = &self.source[label_start..self.pos];

        if label.is_empty() {
            // Malformed heredoc — bail out.
            return;
        }

        // Consume the closing quote on the opening line (if nowdoc or double-quoted
        // heredoc label).
        let closing_quote = if is_nowdoc { b'\'' } else { b'"' };
        if self.current() == Some(closing_quote) {
            self.advance();
        }

        // Skip to the end of the opening line (past the newline).
        while let Some(b) = self.current() {
            self.advance();
            if b == b'\n' {
                break;
            }
        }

        // Now scan lines until we find one that starts with `label` (possibly
        // followed by `;` and/or whitespace then a newline).
        'outer: loop {
            if self.is_at_end() {
                break;
            }

            // Try to match `label` at the current position.
            let remaining = self.source.len() - self.pos;
            if remaining >= label.len() && self.source[self.pos..self.pos + label.len()] == *label {
                let after_label = self.pos + label.len();
                // The closing line may be followed by `;`, optional whitespace,
                // and a newline (or end-of-input).
                let mut check = after_label;
                if self.source.get(check) == Some(&b';') {
                    check += 1;
                }
                // Accept if followed by newline, carriage return, or EOF.
                let terminates = self
                    .source
                    .get(check)
                    .is_none_or(|&b| b == b'\n' || b == b'\r');
                if terminates {
                    // Consume through the end of the closing line.
                    self.pos = check;
                    while let Some(b) = self.current() {
                        self.advance();
                        if b == b'\n' {
                            break;
                        }
                    }
                    break 'outer;
                }
            }

            // Not a match — consume the rest of this line.
            while let Some(b) = self.current() {
                self.advance();
                if b == b'\n' {
                    break;
                }
            }
        }
    }
}

// ── Free helpers ──────────────────────────────────────────────────────────────

/// Returns the short name (last `\`-separated segment) of a PHP qualified name.
///
/// For `"App\\Traits\\HasUuid"` returns `"HasUuid"`. For `"HasUuid"` (no `\`)
/// returns `"HasUuid"` unchanged. The returned value is a slice of `name`.
fn short_name(name: &str) -> &str {
    name.rsplit('\\').next().unwrap_or(name)
}

/// Qualifies `short` with `namespace`, using `\` as the separator.
///
/// When `namespace` is empty (global namespace), returns `short` unchanged so
/// that global-namespace trait uses emit just the bare name rather than `\Foo`.
fn qualify(namespace: &str, short: &str) -> String {
    if namespace.is_empty() {
        short.to_owned()
    } else {
        format!("{}\\{}", namespace, short)
    }
}
