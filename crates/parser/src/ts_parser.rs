//! Lightweight TypeScript import/export parser.
//!
//! Uses the minimal [`Lexer`](crate::token::Lexer) to extract static import
//! and export statements directly from source text. Does NOT extract dynamic
//! `import()` calls — no `ImportRecord` with `is_dynamic = true` is produced.
//!
//! The entry point is [`parse_typescript`], which has the same signature as the
//! OXC-backed version so callers can swap between them without changes.

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::{DiagnosticBag, FileId, Interner, ModuleSpecifier, Span, SymbolId};

use crate::token::{Lexer, TokenKind};
use crate::types::{
    ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile,
};

/// `true` when a TypeScript or JavaScript file has top-level code other than imports and
/// re-exports. Barrel narrowing reads this flag. Local code in a barrel runs for every importer,
/// so only a barrel with `false` is safe to narrow.
pub const TS_HAS_OTHER_STATEMENTS: AnnotationKey<bool> =
    AnnotationKey::new("ts.has_other_statements", TypeTag::Bool);

pub const TS_INLINE_TYPE_ONLY: AnnotationKey<Vec<String>> =
    AnnotationKey::new("ts.inline_type_only", TypeTag::VecString);

#[derive(Default)]
struct TopLevelStatements {
    imports: Vec<ImportRecord>,
    exports: Vec<ExportRecord>,
    has_other_statements: bool,
    inline_type_only: Vec<u32>,
}

#[derive(Default)]
struct SpecifierCounts {
    total: usize,
    type_modified: usize,
}

impl SpecifierCounts {
    fn all_type_modified(&self) -> bool {
        self.total > 0 && self.total == self.type_modified
    }
}

impl TopLevelStatements {
    fn add_import(&mut self, record: Option<ImportRecord>) {
        match record {
            Some(record) => self.imports.push(record),
            None => self.has_other_statements = true,
        }
    }

    fn add_export(&mut self, record: Option<ExportRecord>) {
        match record {
            Some(record) => {
                if matches!(record.kind, ExportKind::Named | ExportKind::Default) {
                    self.has_other_statements = true;
                }
                self.exports.push(record);
            }
            None => self.has_other_statements = true,
        }
    }

    fn into_parsed_file(self, file_id: FileId) -> ParsedFile {
        let mut annotations = Annotations::new();
        annotations.set(&TS_HAS_OTHER_STATEMENTS, &self.has_other_statements);
        if !self.inline_type_only.is_empty() {
            let starts: Vec<String> = self.inline_type_only.iter().map(u32::to_string).collect();
            annotations.set(&TS_INLINE_TYPE_ONLY, &starts);
        }
        ParsedFile {
            file_id,
            imports: self.imports,
            exports: self.exports,
            annotations,
        }
    }
}

/// Parses a TypeScript/TSX source string into a [`ParsedFile`] using the
/// lightweight custom lexer.
///
/// Extracts static import and export declarations. Does NOT extract dynamic
/// `import()` calls — no `ImportRecord` with `is_dynamic = true` is produced.
/// The `is_tsx` and `is_dts` flags are accepted for API compatibility but have
/// no effect. Each span is a byte range of `source`, also when `source` starts
/// with a hashbang line. Always sets [`TS_HAS_OTHER_STATEMENTS`] in the annotations.
pub fn parse_typescript(
    source: &str,
    file_id: FileId,
    _is_tsx: bool,
    _is_dts: bool,
    interner: &mut Interner,
    _diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    let effective_source = strip_hashbang(source);

    let mut lexer = Lexer::new(effective_source);
    let mut statements = TopLevelStatements::default();

    loop {
        let tok = lexer.next_token();
        match tok.kind {
            TokenKind::Import => {
                let record = parse_import(
                    &mut lexer,
                    effective_source,
                    tok.span.start,
                    interner,
                    &mut statements.inline_type_only,
                );
                statements.add_import(record)
            }
            TokenKind::Export => {
                let record = parse_export(
                    &mut lexer,
                    effective_source,
                    tok.span.start,
                    interner,
                    &mut statements.inline_type_only,
                );
                statements.add_export(record)
            }
            // Decorator before export: `@decorator export class …`
            TokenKind::At => {
                skip_decorator(&mut lexer);
                // After skipping the decorator, check if next is Export.
                let next = lexer.peek();
                if next.kind == TokenKind::Export {
                    let export_tok = lexer.next_token();
                    let record = parse_export(
                        &mut lexer,
                        effective_source,
                        export_tok.span.start,
                        interner,
                        &mut statements.inline_type_only,
                    );
                    statements.add_export(record);
                } else if next.kind == TokenKind::At {
                    // Stacked decorators — the main loop will handle the next @.
                    continue;
                }
                // Otherwise: not export after decorator, main loop continues.
            }
            TokenKind::Semicolon => {}
            TokenKind::EOF => break,
            _ => {
                statements.has_other_statements = true;
                let next = lexer.skip_to_next_top_level_import_export();
                match next.kind {
                    TokenKind::Import => {
                        let record = parse_import(
                            &mut lexer,
                            effective_source,
                            next.span.start,
                            interner,
                            &mut statements.inline_type_only,
                        );
                        statements.add_import(record)
                    }
                    TokenKind::Export => {
                        let record = parse_export(
                            &mut lexer,
                            effective_source,
                            next.span.start,
                            interner,
                            &mut statements.inline_type_only,
                        );
                        statements.add_export(record)
                    }
                    TokenKind::EOF => break,
                    _ => {}
                }
            }
        }
    }

    let hashbang_length = (source.len() - effective_source.len()) as u32;
    if hashbang_length > 0 {
        let import_spans = statements.imports.iter_mut().map(|import| &mut import.span);
        let export_spans = statements.exports.iter_mut().map(|export| &mut export.span);
        for span in import_spans.chain(export_spans) {
            span.start += hashbang_length;
            span.end += hashbang_length;
        }
    }

    statements.into_parsed_file(file_id)
}

/// Skip hashbang line if present (e.g. `#!/usr/bin/env node`).
fn strip_hashbang(source: &str) -> &str {
    if source.starts_with("#!") {
        match source.find('\n') {
            Some(pos) => &source[pos + 1..],
            None => "",
        }
    } else {
        source
    }
}

/// Reports whether `source` has a line that starts like a static `import`
/// or a re-export and that [`parse_typescript`] did not read into `parsed`.
///
/// The scanner skips such a line for a valid reason (the text is inside a
/// template literal, a comment, or a nested block) or because it lost its
/// position, for example after a construct it read as a string start. This
/// check cannot tell the two apart; it is a cheap trigger for a second pass
/// with a full parser, which can. `parsed` must be the direct result of
/// [`parse_typescript`] for the same `source`.
pub fn has_unscanned_module_statement(source: &str, parsed: &ParsedFile) -> bool {
    let source = source.as_bytes();
    let mut scanned: Vec<u32> = parsed
        .imports
        .iter()
        .map(|import| import.span.start)
        .chain(parsed.exports.iter().map(|export| export.span.start))
        .collect();
    scanned.sort_unstable();
    let is_unscanned = |keyword: usize, opens_statement: fn(&[u8]) -> bool| {
        starts_line(source, keyword)
            && opens_statement(&source[keyword + 6..])
            && scanned.binary_search(&(keyword as u32)).is_err()
    };
    memchr::memmem::find_iter(source, b"import")
        .any(|keyword| is_unscanned(keyword, opens_static_import))
        || memchr::memmem::find_iter(source, b"export")
            .any(|keyword| is_unscanned(keyword, opens_export_clause))
}

/// Returns `true` when only spaces and tabs come before `pos` on its line.
fn starts_line(source: &[u8], pos: usize) -> bool {
    source[..pos]
        .iter()
        .rev()
        .take_while(|&&byte| byte != b'\n')
        .all(|&byte| byte == b' ' || byte == b'\t')
}

/// Returns `true` when the text after an `import` keyword can open a static
/// import: a binding, a `{`, a `*`, or a specifier string on the same line.
/// A binding with `=` after it opens an `import x = require(...)` declaration,
/// which is not a static import.
fn opens_static_import(rest: &[u8]) -> bool {
    match rest.first() {
        Some(b'{' | b'*' | b'"' | b'\'') => true,
        Some(b' ' | b'\t') => {
            let clause = skip_blanks(rest);
            match clause.first() {
                Some(b'{' | b'*' | b'"' | b'\'') => true,
                Some(&byte) if is_binding_byte(byte) && !byte.is_ascii_digit() => {
                    !opens_import_equals(clause)
                }
                _ => false,
            }
        }
        _ => false,
    }
}

fn is_binding_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}

fn opens_import_equals(clause: &[u8]) -> bool {
    let binding = clause
        .iter()
        .take_while(|&&byte| is_binding_byte(byte))
        .count();
    skip_blanks(&clause[binding..]).first() == Some(&b'=')
}

/// Returns `true` when the text after an `export` keyword opens an export
/// clause that can name a source module: `{`, `*`, `type {` or `type *`.
fn opens_export_clause(rest: &[u8]) -> bool {
    let rest = skip_blanks(rest);
    match rest.first() {
        Some(b'{' | b'*') => true,
        Some(b't') if rest.starts_with(b"type") => {
            matches!(skip_blanks(&rest[4..]).first(), Some(b'{' | b'*'))
        }
        _ => false,
    }
}

/// Returns `text` without its leading spaces and tabs.
fn skip_blanks(text: &[u8]) -> &[u8] {
    let blanks = text
        .iter()
        .take_while(|&&byte| byte == b' ' || byte == b'\t')
        .count();
    &text[blanks..]
}

/// Skip a decorator expression: `@ident.chain(args)`.
///
/// Consumes the identifier chain (dot-separated names) and an optional
/// balanced-parentheses argument list. Does NOT parse the arguments.
fn skip_decorator(lexer: &mut Lexer<'_>) {
    // Consume identifier chain: @ident.ident.ident
    loop {
        let tok = lexer.next_token();
        if tok.kind != TokenKind::Ident {
            break;
        }
        if lexer.peek().kind == TokenKind::Dot {
            lexer.next_token(); // consume `.`
        } else {
            break;
        }
    }

    // Optional parenthesised arguments: @decorator(args)
    if lexer.peek().kind == TokenKind::LParen {
        lexer.next_token(); // consume `(`
        let mut depth: u32 = 1;
        while depth > 0 {
            let tok = lexer.next_token();
            match tok.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => depth -= 1,
                TokenKind::EOF => break,
                _ => {}
            }
        }
    }
}

// ── Import parsing ───────────────────────────────────────────────────────────

/// Accumulated binding information for an import being parsed.
struct ImportBindings {
    /// The default binding, e.g. `Foo` in `import Foo from '…'`.
    default: Option<SymbolId>,
    /// The namespace binding, e.g. `ns` in `import * as ns from '…'`.
    namespace: Option<SymbolId>,
    /// Named bindings from `{ a, b as c }`.
    names: Vec<ImportedName>,
    /// Whether the import carries the `type` modifier.
    is_type_only: bool,
    counts: SpecifierCounts,
}

/// Parse a single static `import` declaration.
///
/// Called when the lexer has already consumed the `import` keyword. Returns
/// `None` if the statement cannot be parsed (e.g. a dynamic `import()` call).
fn parse_import(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
    inline_type_only: &mut Vec<u32>,
) -> Option<ImportRecord> {
    // Bail on dynamic import: `import(…)`
    if lexer.peek().kind == TokenKind::LParen {
        return None;
    }

    let mut bindings = ImportBindings {
        default: None,
        namespace: None,
        names: Vec::new(),
        is_type_only: false,
        counts: SpecifierCounts::default(),
    };

    // Detect `import type …` — but only when `type` is followed by `{`, `*`,
    // or an identifier. If followed by `from` it means `import type from '…'`
    // where `type` is the default binding name.
    if lexer.peek().kind == TokenKind::Type {
        lexer.next_token(); // consume `type`
        let after_type = lexer.peek().kind;
        if matches!(
            after_type,
            TokenKind::LBrace | TokenKind::Star | TokenKind::Ident
        ) {
            bindings.is_type_only = true;
        } else {
            // `type` is the default binding identifier.
            bindings.default = Some(SymbolId::new(interner.intern("type")));
            return finish_with_from(lexer, source, start, &bindings, interner, inline_type_only);
        }
    }

    let tok = lexer.next_token();
    match tok.kind {
        // Side-effect import: `import './mod'`
        TokenKind::StringLiteral => {
            let specifier = strip_quotes_and_intern(source, tok.span, interner);
            return Some(ImportRecord {
                specifier,
                names: Vec::new(),
                default: None,
                namespace: None,
                is_type_only: bindings.is_type_only,
                is_side_effect: true,
                is_dynamic: false,
                span: Span {
                    start,
                    end: tok.span.end,
                },
            });
        }

        // Named imports: `{ a, b as c }`
        TokenKind::LBrace => {
            bindings.names = parse_named_bindings(lexer, source, interner, &mut bindings.counts);
        }

        // Namespace import: `* as ns`
        TokenKind::Star => {
            bindings.namespace = parse_namespace_binding(lexer, source, interner);
        }

        // Default import, possibly combined with named or namespace.
        TokenKind::Ident => {
            let ident_text = &source[tok.span.start as usize..tok.span.end as usize];
            bindings.default = Some(SymbolId::new(interner.intern(ident_text)));

            if lexer.peek().kind == TokenKind::Comma {
                lexer.next_token(); // consume `,`
                match lexer.peek().kind {
                    TokenKind::LBrace => {
                        lexer.next_token(); // consume `{`
                        bindings.names =
                            parse_named_bindings(lexer, source, interner, &mut bindings.counts);
                    }
                    TokenKind::Star => {
                        lexer.next_token(); // consume `*`
                        bindings.namespace = parse_namespace_binding(lexer, source, interner);
                    }
                    _ => {}
                }
            }
        }

        _ => return None,
    }

    finish_with_from(lexer, source, start, &bindings, interner, inline_type_only)
}

/// Expect `from <StringLiteral>` and build the final [`ImportRecord`].
fn finish_with_from(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    bindings: &ImportBindings,
    interner: &mut Interner,
    inline_type_only: &mut Vec<u32>,
) -> Option<ImportRecord> {
    if lexer.next_token().kind != TokenKind::From {
        return None;
    }

    let str_tok = lexer.next_token();
    if str_tok.kind != TokenKind::StringLiteral {
        return None;
    }

    let specifier = strip_quotes_and_intern(source, str_tok.span, interner);

    if !bindings.is_type_only
        && bindings.default.is_none()
        && bindings.namespace.is_none()
        && bindings.counts.all_type_modified()
    {
        inline_type_only.push(start);
    }

    Some(ImportRecord {
        specifier,
        names: bindings.names.clone(),
        default: bindings.default,
        namespace: bindings.namespace,
        is_type_only: bindings.is_type_only,
        is_side_effect: false,
        is_dynamic: false,
        span: Span {
            start,
            end: str_tok.span.end,
        },
    })
}

// ── Binding helpers ──────────────────────────────────────────────────────────

/// Parse the contents of a named import clause `{ a, b as c, … }`.
///
/// Assumes the opening `{` has already been consumed.
fn parse_named_bindings(
    lexer: &mut Lexer<'_>,
    source: &str,
    interner: &mut Interner,
    counts: &mut SpecifierCounts,
) -> Vec<ImportedName> {
    let mut names = Vec::new();

    loop {
        let mut tok = lexer.next_token();
        let mut type_modified = false;
        match tok.kind {
            TokenKind::RBrace | TokenKind::EOF => break,
            TokenKind::Comma => continue,
            TokenKind::Type if lexer.peek().kind == TokenKind::Ident => {
                tok = lexer.next_token();
                type_modified = true;
            }
            _ => {}
        }
        counts.total += 1;
        if type_modified {
            counts.type_modified += 1;
        }
        let imported_text = &source[tok.span.start as usize..tok.span.end as usize];
        let imported_id = interner.intern(imported_text);

        if lexer.peek().kind == TokenKind::As {
            lexer.next_token(); // consume `as`
            let alias_tok = lexer.next_token();
            let local_text = &source[alias_tok.span.start as usize..alias_tok.span.end as usize];
            let local_id = interner.intern(local_text);
            names.push(ImportedName {
                local: SymbolId::new(local_id),
                imported: SymbolId::new(imported_id),
            });
        } else {
            names.push(ImportedName {
                local: SymbolId::new(imported_id),
                imported: SymbolId::new(imported_id),
            });
        }
    }

    names
}

/// Parse `* as ns` — assumes `*` has already been consumed.
fn parse_namespace_binding(
    lexer: &mut Lexer<'_>,
    source: &str,
    interner: &mut Interner,
) -> Option<SymbolId> {
    if lexer.peek().kind != TokenKind::As {
        return None;
    }
    lexer.next_token(); // consume `as`

    let alias_tok = lexer.next_token();
    if alias_tok.kind != TokenKind::Ident {
        return None;
    }

    let alias_text = &source[alias_tok.span.start as usize..alias_tok.span.end as usize];
    Some(SymbolId::new(interner.intern(alias_text)))
}

// ── String helpers ───────────────────────────────────────────────────────────

/// Intern a module specifier, stripping the surrounding quote characters.
fn strip_quotes_and_intern(source: &str, span: Span, interner: &mut Interner) -> ModuleSpecifier {
    let raw = &source[span.start as usize..span.end as usize];
    let mut characters = raw.chars();
    let inner = match characters.next() {
        Some(quote) => {
            let body = characters.as_str();
            body.strip_suffix(quote).unwrap_or(body)
        }
        None => raw,
    };
    ModuleSpecifier::new(interner.intern(inner))
}

/// Extract the source text for a token span.
fn span_text(source: &str, span: Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

// ── Export parsing ───────────────────────────────────────────────────────────

/// Parse a single `export` statement. Called after the `export` keyword.
fn parse_export(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
    inline_type_only: &mut Vec<u32>,
) -> Option<ExportRecord> {
    let tok = lexer.next_token();
    match tok.kind {
        // export { a, b } [from '…']
        TokenKind::LBrace => {
            parse_export_clause(lexer, source, start, interner, false, inline_type_only)
        }

        // export * [as ns] from '…'
        TokenKind::Star => parse_export_star(lexer, source, start, interner, false),

        // export type …
        TokenKind::Type => parse_export_type(lexer, source, start, interner),

        // export default …
        TokenKind::Default => parse_export_default(lexer, source, start, interner),

        // export const/let/var name = …
        TokenKind::Const | TokenKind::Let | TokenKind::Var => {
            let name_tok = lexer.next_token();
            if name_tok.kind == TokenKind::Ident {
                let sym = SymbolId::new(interner.intern(span_text(source, name_tok.span)));
                Some(ExportRecord {
                    kind: ExportKind::Named,
                    names: vec![ExportedName {
                        local: sym,
                        exported: sym,
                    }],
                    is_type_only: false,
                    span: Span {
                        start,
                        end: name_tok.span.end,
                    },
                })
                // Body/initializer skipped by the main loop calling skip_to_next
            } else {
                None
            }
        }

        // export function/class/interface/enum Name …
        TokenKind::Function | TokenKind::Class | TokenKind::Interface | TokenKind::Enum => {
            let name_tok = lexer.next_token();
            if name_tok.kind == TokenKind::Ident {
                let sym = SymbolId::new(interner.intern(span_text(source, name_tok.span)));
                Some(ExportRecord {
                    kind: ExportKind::Named,
                    names: vec![ExportedName {
                        local: sym,
                        exported: sym,
                    }],
                    is_type_only: false,
                    span: Span {
                        start,
                        end: name_tok.span.end,
                    },
                })
            } else {
                None
            }
        }

        _ => None,
    }
}

/// Parse `{ a, b as c } [from '…']` after the opening `{`.
fn parse_export_clause(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
    is_type_only: bool,
    inline_type_only: &mut Vec<u32>,
) -> Option<ExportRecord> {
    let mut counts = SpecifierCounts::default();
    let names = parse_export_named_bindings(lexer, source, interner, &mut counts);

    // Check for `from '…'` — makes it a re-export.
    if lexer.peek().kind == TokenKind::From {
        lexer.next_token(); // consume `from`
        let str_tok = lexer.next_token();
        if str_tok.kind == TokenKind::StringLiteral {
            let source_spec = strip_quotes_and_intern(source, str_tok.span, interner);
            if !is_type_only && counts.all_type_modified() {
                inline_type_only.push(start);
            }
            return Some(ExportRecord {
                kind: ExportKind::ReExportNamed {
                    source: source_spec,
                },
                names,
                is_type_only,
                span: Span {
                    start,
                    end: str_tok.span.end,
                },
            });
        }
    }

    Some(ExportRecord {
        kind: ExportKind::Named,
        names,
        is_type_only,
        span: Span {
            start,
            end: lexer.peek().span.start,
        },
    })
}

/// Parse the specifiers inside `{ a, b as c, type Foo }` for exports.
///
/// Handles per-specifier `type` modifier: `{ type Foo, bar }`.
fn parse_export_named_bindings(
    lexer: &mut Lexer<'_>,
    source: &str,
    interner: &mut Interner,
    counts: &mut SpecifierCounts,
) -> Vec<ExportedName> {
    let mut names = Vec::new();
    loop {
        let tok = lexer.next_token();
        match tok.kind {
            TokenKind::RBrace | TokenKind::EOF => break,
            TokenKind::Comma => continue,
            // Per-specifier `type` modifier — consume, then read actual name.
            TokenKind::Type => {
                let next = lexer.peek();
                match next.kind {
                    TokenKind::Ident => {
                        counts.total += 1;
                        counts.type_modified += 1;
                        let name_tok = lexer.next_token();
                        let (local, exported) =
                            parse_export_maybe_alias(lexer, source, name_tok.span, interner);
                        names.push(ExportedName { local, exported });
                    }
                    TokenKind::Comma | TokenKind::RBrace | TokenKind::EOF => {
                        counts.total += 1;
                        // `type` is itself the export name.
                        let sym = SymbolId::new(interner.intern("type"));
                        names.push(ExportedName {
                            local: sym,
                            exported: sym,
                        });
                    }
                    _ => {}
                }
            }
            _ => {
                counts.total += 1;
                let (local, exported) = parse_export_maybe_alias(lexer, source, tok.span, interner);
                names.push(ExportedName { local, exported });
            }
        }
    }
    names
}

/// Check for `as alias` after an export specifier name.
/// Returns `(local, exported)`.
fn parse_export_maybe_alias(
    lexer: &mut Lexer<'_>,
    source: &str,
    name_span: Span,
    interner: &mut Interner,
) -> (SymbolId, SymbolId) {
    let name_text = span_text(source, name_span);
    if lexer.peek().kind == TokenKind::As {
        lexer.next_token(); // consume `as`
        let alias_tok = lexer.next_token();
        let alias_text = span_text(source, alias_tok.span);
        (
            SymbolId::new(interner.intern(name_text)),
            SymbolId::new(interner.intern(alias_text)),
        )
    } else {
        let sym = SymbolId::new(interner.intern(name_text));
        (sym, sym)
    }
}

/// Parse `* [as ns] from '…'`.
fn parse_export_star(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
    is_type_only: bool,
) -> Option<ExportRecord> {
    let namespace = if lexer.peek().kind == TokenKind::As {
        lexer.next_token(); // consume `as`
        let name_tok = lexer.next_token();
        if name_tok.kind == TokenKind::Ident {
            Some(SymbolId::new(
                interner.intern(span_text(source, name_tok.span)),
            ))
        } else {
            None
        }
    } else {
        None
    };

    if lexer.next_token().kind != TokenKind::From {
        return None;
    }
    let str_tok = lexer.next_token();
    if str_tok.kind != TokenKind::StringLiteral {
        return None;
    }

    let source_spec = strip_quotes_and_intern(source, str_tok.span, interner);
    let kind = match namespace {
        Some(ns) => ExportKind::ReExportNamespace {
            source: source_spec,
            namespace: ns,
        },
        None => ExportKind::ReExportWildcard {
            source: source_spec,
        },
    };

    Some(ExportRecord {
        kind,
        names: vec![],
        is_type_only,
        span: Span {
            start,
            end: str_tok.span.end,
        },
    })
}

/// Dispatch `export type …` — could be type-only clause, wildcard, or type alias.
fn parse_export_type(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    let tok = lexer.next_token();
    match tok.kind {
        // export type { … }
        TokenKind::LBrace => {
            parse_export_clause(lexer, source, start, interner, true, &mut Vec::new())
        }

        // export type * …
        TokenKind::Star => parse_export_star(lexer, source, start, interner, true),

        // export type Foo …
        TokenKind::Ident => {
            let name = span_text(source, tok.span);
            // Check for `=` → type alias: `export type Foo = …`
            if lexer.peek().kind == TokenKind::Eq {
                let sym = SymbolId::new(interner.intern(name));
                Some(ExportRecord {
                    kind: ExportKind::Named,
                    names: vec![ExportedName {
                        local: sym,
                        exported: sym,
                    }],
                    is_type_only: true,
                    span: Span {
                        start,
                        end: tok.span.end,
                    },
                })
                // Initializer skipped by main loop
            } else {
                // `type` used as an identifier name (rare)
                let sym = SymbolId::new(interner.intern(name));
                Some(ExportRecord {
                    kind: ExportKind::Named,
                    names: vec![ExportedName {
                        local: sym,
                        exported: sym,
                    }],
                    is_type_only: false,
                    span: Span {
                        start,
                        end: tok.span.end,
                    },
                })
            }
        }

        _ => None,
    }
}

/// Parse `export default …`.
fn parse_export_default(
    lexer: &mut Lexer<'_>,
    source: &str,
    start: u32,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    let tok = lexer.next_token();

    let names = match tok.kind {
        TokenKind::Function | TokenKind::Class => {
            if lexer.peek().kind == TokenKind::Ident {
                let name_tok = lexer.next_token();
                let local_sym = SymbolId::new(interner.intern(span_text(source, name_tok.span)));
                let default_sym = SymbolId::new(interner.intern("default"));
                vec![ExportedName {
                    local: local_sym,
                    exported: default_sym,
                }]
            } else {
                vec![]
            }
        }
        _ => vec![],
    };

    Some(ExportRecord {
        kind: ExportKind::Default,
        names,
        is_type_only: false,
        span: Span {
            start,
            end: tok.span.end,
        },
    })
    // Body/expression skipped by main loop
}
