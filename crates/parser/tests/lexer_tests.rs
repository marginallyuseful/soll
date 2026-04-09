use filescope_core::Span;
use filescope_parser::token::{Lexer, Token, TokenKind};

// ── LPARSE-001: Type construction tests ──────────────────────────────────────

#[test]
fn lexer_token_types_all_keyword_variants_exist() {
    let kinds = [
        TokenKind::Import,
        TokenKind::Export,
        TokenKind::From,
        TokenKind::As,
        TokenKind::Default,
        TokenKind::Type,
        TokenKind::Const,
        TokenKind::Let,
        TokenKind::Var,
        TokenKind::Function,
        TokenKind::Class,
        TokenKind::Interface,
        TokenKind::Enum,
    ];
    // Verify all keyword variants are distinct.
    for (i, a) in kinds.iter().enumerate() {
        for (j, b) in kinds.iter().enumerate() {
            if i != j {
                assert_ne!(a, b, "keyword variants {i} and {j} must be distinct");
            }
        }
    }
}

#[test]
fn lexer_token_types_all_punctuation_variants_exist() {
    let kinds = [
        TokenKind::Star,
        TokenKind::Comma,
        TokenKind::Semicolon,
        TokenKind::LBrace,
        TokenKind::RBrace,
        TokenKind::LParen,
        TokenKind::RParen,
        TokenKind::At,
        TokenKind::Dot,
        TokenKind::Eq,
    ];
    for (i, a) in kinds.iter().enumerate() {
        for (j, b) in kinds.iter().enumerate() {
            if i != j {
                assert_ne!(a, b, "punctuation variants {i} and {j} must be distinct");
            }
        }
    }
}

#[test]
fn lexer_token_types_literal_and_control_variants() {
    assert_ne!(TokenKind::StringLiteral, TokenKind::Ident);
    assert_ne!(TokenKind::Ident, TokenKind::EOF);
    assert_ne!(TokenKind::StringLiteral, TokenKind::EOF);
}

#[test]
fn lexer_token_types_token_struct_construction() {
    let tok = Token {
        kind: TokenKind::Import,
        span: Span { start: 0, end: 6 },
    };
    assert_eq!(tok.kind, TokenKind::Import);
    assert_eq!(tok.span.start, 0);
    assert_eq!(tok.span.end, 6);
}

#[test]
fn lexer_token_types_token_kind_is_copy() {
    let kind = TokenKind::Export;
    let copy = kind;
    assert_eq!(kind, copy);
}

#[test]
fn lexer_token_types_token_is_copy() {
    let tok = Token {
        kind: TokenKind::From,
        span: Span { start: 7, end: 11 },
    };
    let copy = tok;
    assert_eq!(tok, copy);
}

#[test]
fn lexer_token_types_lexer_new_compiles() {
    let _lexer = Lexer::new("import { foo } from './bar';");
    // Just verifying construction doesn't panic.
}

#[test]
fn lexer_token_types_lexer_brace_depth_starts_at_zero() {
    let lexer = Lexer::new("");
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_token_types_lexer_span_text() {
    let source = "import { foo } from './bar';";
    let lexer = Lexer::new(source);
    let text = lexer.span_text(Span { start: 0, end: 6 });
    assert_eq!(text, "import");
}

#[test]
fn lexer_token_types_eof_on_empty_input() {
    let mut lexer = Lexer::new("");
    let tok = lexer.next_token();
    assert_eq!(tok.kind, TokenKind::EOF);
}

// ── LPARSE-002: Core lexer tokenization tests ────────────────────────────────

/// Helper: collect all tokens from a source string.
fn tokenize(source: &str) -> Vec<Token> {
    let mut lexer = Lexer::new(source);
    let mut tokens = Vec::new();
    loop {
        let tok = lexer.next_token();
        tokens.push(tok);
        if tok.kind == TokenKind::EOF {
            break;
        }
    }
    tokens
}

/// Helper: collect just the token kinds from a source string.
fn token_kinds(source: &str) -> Vec<TokenKind> {
    tokenize(source).into_iter().map(|t| t.kind).collect()
}

#[test]
fn lexer_core_import_statement_tokens() {
    let kinds = token_kinds("import { foo } from './bar';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::LBrace,
            TokenKind::Ident, // foo
            TokenKind::RBrace,
            TokenKind::From,
            TokenKind::StringLiteral, // './bar'
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_export_with_braces() {
    let kinds = token_kinds("export { a, b };");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Export,
            TokenKind::LBrace,
            TokenKind::Ident, // a
            TokenKind::Comma,
            TokenKind::Ident, // b
            TokenKind::RBrace,
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_string_literal_single_quotes() {
    let tokens = tokenize("'hello world'");
    assert_eq!(tokens[0].kind, TokenKind::StringLiteral);
    let lexer = Lexer::new("'hello world'");
    assert_eq!(lexer.span_text(tokens[0].span), "'hello world'");
}

#[test]
fn lexer_core_string_literal_double_quotes() {
    let tokens = tokenize("\"hello world\"");
    assert_eq!(tokens[0].kind, TokenKind::StringLiteral);
    let lexer = Lexer::new("\"hello world\"");
    assert_eq!(lexer.span_text(tokens[0].span), "\"hello world\"");
}

#[test]
fn lexer_core_string_literal_with_escapes() {
    let source = r#"'it\'s escaped'"#;
    let tokens = tokenize(source);
    assert_eq!(tokens[0].kind, TokenKind::StringLiteral);
    let lexer = Lexer::new(source);
    assert_eq!(lexer.span_text(tokens[0].span), source);
}

#[test]
fn lexer_core_string_literal_with_backslash_escape() {
    let source = r#"'path\\to\\file'"#;
    let tokens = tokenize(source);
    assert_eq!(tokens[0].kind, TokenKind::StringLiteral);
    let lexer = Lexer::new(source);
    assert_eq!(lexer.span_text(tokens[0].span), source);
}

#[test]
fn lexer_core_line_comment_skipped() {
    let kinds = token_kinds("import // this is a comment\n'foo';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::StringLiteral,
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_block_comment_skipped() {
    let kinds = token_kinds("import /* block comment */ 'foo';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::StringLiteral,
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_template_literal_skipped() {
    let kinds = token_kinds("import `template` 'foo';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            // template literal is skipped entirely
            TokenKind::StringLiteral, // 'foo'
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_template_literal_with_expression_skipped() {
    // Template literal with ${} expression should be fully skipped.
    let kinds = token_kinds("import `hello ${world}` 'foo';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::StringLiteral, // 'foo'
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_nested_template_literal_skipped() {
    let kinds = token_kinds("import `outer ${`inner`}` 'foo';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::StringLiteral,
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_brace_depth_tracking() {
    let mut lexer = Lexer::new("{ { } }");
    assert_eq!(lexer.brace_depth(), 0);

    lexer.next_token(); // {
    assert_eq!(lexer.brace_depth(), 1);

    lexer.next_token(); // {
    assert_eq!(lexer.brace_depth(), 2);

    lexer.next_token(); // }
    assert_eq!(lexer.brace_depth(), 1);

    lexer.next_token(); // }
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_core_keyword_vs_identifier() {
    let kinds = token_kinds("import myImport fromSource");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::Ident, // myImport — not a keyword
            TokenKind::Ident, // fromSource — not a keyword (contains "from" but longer)
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_all_keywords_recognized() {
    let kinds = token_kinds(
        "import export from as default type const let var function class interface enum",
    );
    assert_eq!(
        kinds,
        vec![
            TokenKind::Import,
            TokenKind::Export,
            TokenKind::From,
            TokenKind::As,
            TokenKind::Default,
            TokenKind::Type,
            TokenKind::Const,
            TokenKind::Let,
            TokenKind::Var,
            TokenKind::Function,
            TokenKind::Class,
            TokenKind::Interface,
            TokenKind::Enum,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_all_punctuation_recognized() {
    let kinds = token_kinds("* , ; { } ( ) @ . =");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Star,
            TokenKind::Comma,
            TokenKind::Semicolon,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::At,
            TokenKind::Dot,
            TokenKind::Eq,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_peek_does_not_advance() {
    let mut lexer = Lexer::new("import from");
    let peeked = lexer.peek();
    assert_eq!(peeked.kind, TokenKind::Import);
    let next = lexer.next_token();
    assert_eq!(next.kind, TokenKind::Import);
    let next2 = lexer.next_token();
    assert_eq!(next2.kind, TokenKind::From);
}

#[test]
fn lexer_core_peek_twice_returns_same_token() {
    let mut lexer = Lexer::new("export");
    let peek1 = lexer.peek();
    let peek2 = lexer.peek();
    assert_eq!(peek1, peek2);
}

#[test]
fn lexer_core_whitespace_varieties_skipped() {
    // Tabs, carriage returns, newlines, spaces — all skipped.
    let kinds = token_kinds("import\t\r\n  from");
    assert_eq!(
        kinds,
        vec![TokenKind::Import, TokenKind::From, TokenKind::EOF]
    );
}

#[test]
fn lexer_core_dollar_identifier() {
    let kinds = token_kinds("$foo _bar");
    assert_eq!(
        kinds,
        vec![TokenKind::Ident, TokenKind::Ident, TokenKind::EOF]
    );
}

#[test]
fn lexer_core_identifier_with_digits() {
    let kinds = token_kinds("foo123 bar_456");
    assert_eq!(
        kinds,
        vec![TokenKind::Ident, TokenKind::Ident, TokenKind::EOF]
    );
}

#[test]
fn lexer_core_unrecognized_bytes_skipped() {
    // Characters like + - : etc. are not in our token set — they get skipped.
    let kinds = token_kinds("import + - : from");
    assert_eq!(
        kinds,
        vec![TokenKind::Import, TokenKind::From, TokenKind::EOF]
    );
}

#[test]
fn lexer_core_span_positions_correct() {
    let source = "import { foo } from './bar';";
    let tokens = tokenize(source);
    let lexer = Lexer::new(source);

    assert_eq!(lexer.span_text(tokens[0].span), "import");
    assert_eq!(lexer.span_text(tokens[1].span), "{");
    assert_eq!(lexer.span_text(tokens[2].span), "foo");
    assert_eq!(lexer.span_text(tokens[3].span), "}");
    assert_eq!(lexer.span_text(tokens[4].span), "from");
    assert_eq!(lexer.span_text(tokens[5].span), "'./bar'");
    assert_eq!(lexer.span_text(tokens[6].span), ";");
}

#[test]
fn lexer_core_export_default_function_tokens() {
    let kinds = token_kinds("export default function foo() {}");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Export,
            TokenKind::Default,
            TokenKind::Function,
            TokenKind::Ident, // foo
            TokenKind::LParen,
            TokenKind::RParen,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_export_type_star_tokens() {
    let kinds = token_kinds("export type * from './mod';");
    assert_eq!(
        kinds,
        vec![
            TokenKind::Export,
            TokenKind::Type,
            TokenKind::Star,
            TokenKind::From,
            TokenKind::StringLiteral,
            TokenKind::Semicolon,
            TokenKind::EOF,
        ]
    );
}

#[test]
fn lexer_core_brace_depth_no_underflow() {
    // Extra closing braces should not underflow past 0.
    let mut lexer = Lexer::new("} }");
    lexer.next_token(); // }
    assert_eq!(lexer.brace_depth(), 0); // saturated at 0, not underflowed
    lexer.next_token(); // }
    assert_eq!(lexer.brace_depth(), 0);
}

// ── LPARSE-003: Skip mode and regex handling tests ───────────────────────────

#[test]
fn lexer_skip_function_body_to_next_export() {
    let source = "function foo() { return 1; } export { foo };";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token();
    assert_eq!(first.kind, TokenKind::Function);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Export);
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_skip_nested_braces_to_next_import() {
    let source = "const x = { a: { b: 1 } }; import { foo } from './mod';";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Import);
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_skip_regex_with_braces_no_depth_change() {
    // Regex /a{2,3}/g contains braces that must NOT affect brace_depth.
    let source = "const r = /a{2,3}/g; export { r };";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Export);
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_skip_division_not_regex() {
    // `x / y` — the `/` after identifier is division, not regex start.
    let source = "const z = x / y; export { z };";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Export);
    assert_eq!(lexer.brace_depth(), 0);
}

#[test]
fn lexer_skip_to_eof_when_no_imports_exports() {
    let source = "const x = 1; const y = 2;";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::EOF);
}

#[test]
fn lexer_skip_string_containing_import_keyword() {
    // 'import' inside a string must not match as a keyword.
    let source = "const x = 'import foo'; export { x };";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Export);
}

#[test]
fn lexer_skip_string_containing_export_keyword() {
    let source = r#"const x = "export default"; import { y } from './mod';"#;
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // const
    assert_eq!(first.kind, TokenKind::Const);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Import);
}

#[test]
fn lexer_skip_import_inside_function_not_matched() {
    // `import` at brace_depth > 0 should not be returned.
    let source = "function f() { import('./x'); } export { f };";
    let mut lexer = Lexer::new(source);
    let first = lexer.next_token(); // function
    assert_eq!(first.kind, TokenKind::Function);
    let found = lexer.skip_to_next_top_level_import_export();
    assert_eq!(found.kind, TokenKind::Export);
}
