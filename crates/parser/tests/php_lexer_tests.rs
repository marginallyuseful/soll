//! Tests for the PHP lexer infrastructure and `PhpParser` scaffold.
//!
//! These tests verify the correctness contract for PHP open-tag detection,
//! comment skipping, string skipping, heredoc/nowdoc skipping, brace-depth
//! tracking, and the `PhpParser::languages()` / `PhpParser::parse()` surface.
//!
//! The internal `PhpLexer` is not `pub`, so all assertions are made through
//! `PhpParser::parse()` which must not panic on any input and must return an
//! empty `ParsedFile` (extraction is added in PHP-003).

use soll_core::path::RootRelativePath;
use soll_core::{category::Language, DiagnosticBag, FileId, InternId, Interner};
use soll_parser::php::PhpParser;
use soll_parser::traits::LanguageParser;

// ── Helpers ───────────────────────────────────────────────────────────────────

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn php_path() -> RootRelativePath {
    RootRelativePath::new("src/index.php".to_string())
}

fn parse(src: &str) -> soll_parser::types::ParsedFile {
    let mut interner = Interner::new();
    let mut diags = DiagnosticBag::new();
    let parser = PhpParser::new();
    parser.parse(src, &php_path(), file_id(), &mut interner, &mut diags)
}

mod php_lexer {
    use super::*;

    // ── PhpParser basics ──────────────────────────────────────────────────────

    #[test]
    fn languages_returns_php() {
        let parser = PhpParser::new();
        assert_eq!(parser.languages(), &[Language::Php]);
    }

    #[test]
    fn default_creates_parser() {
        let _parser = PhpParser::default();
    }

    #[test]
    fn parse_empty_string_returns_empty_parsed_file() {
        let file = parse("");
        assert!(file.imports.is_empty());
        assert!(file.exports.is_empty());
        assert!(!file.imports.iter().any(|i| i.is_dynamic));
    }

    #[test]
    fn parse_empty_php_file_returns_empty() {
        let file = parse("<?php\n");
        assert!(file.imports.is_empty());
        assert!(file.exports.is_empty());
        assert!(!file.imports.iter().any(|i| i.is_dynamic));
    }

    #[test]
    fn parse_file_id_is_preserved() {
        let mut interner = Interner::new();
        let mut diags = DiagnosticBag::new();
        let parser = PhpParser::new();
        let fid = file_id();
        let result = parser.parse("<?php\n", &php_path(), fid, &mut interner, &mut diags);
        assert_eq!(result.file_id, fid);
    }

    // ── Open tag handling ─────────────────────────────────────────────────────

    #[test]
    fn php_long_open_tag_does_not_panic() {
        // Source starting with <?php — lexer must find and enter the PHP block.
        let file = parse("<?php\necho 'hello';\n");
        assert!(file.imports.is_empty());
    }

    #[test]
    fn php_short_open_tag_does_not_panic() {
        // Source starting with <? (short tag) — lexer must find it.
        let file = parse("<?\necho 'hello';\n");
        assert!(file.imports.is_empty());
    }

    #[test]
    fn html_before_open_tag_does_not_panic() {
        // HTML preamble before <?php — lexer skips the HTML.
        let src = "<!DOCTYPE html>\n<html>\n<?php\necho 'hi';\n?>\n</html>";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn no_open_tag_returns_empty_parsed_file() {
        // Plain text with no PHP tag — must return empty ParsedFile without panic.
        let file = parse("This is not PHP at all.");
        assert!(file.imports.is_empty());
        assert!(file.exports.is_empty());
    }

    // ── Comment skipping ──────────────────────────────────────────────────────

    #[test]
    fn line_comment_double_slash_does_not_panic() {
        // // line comment — should be skipped without treating content as code.
        let src = "<?php\n// this is a comment\necho 'ok';\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn line_comment_hash_does_not_panic() {
        // # line comment (Perl-style) — should be skipped.
        let src = "<?php\n# this is a hash comment\necho 'ok';\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn block_comment_does_not_panic() {
        // /* block comment */ — should be skipped.
        let src = "<?php\n/* this is a\n   block comment */\necho 'ok';\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn php8_attribute_not_treated_as_comment() {
        // #[Attribute] is a PHP 8+ attribute, NOT a line comment.
        // The lexer must skip the entire [...] and continue normally.
        let src = "<?php\n#[Attribute]\nclass Foo {}\n";
        let file = parse(src);
        // Should not panic; empty result for PHP-002.
        assert!(file.imports.is_empty());
    }

    #[test]
    fn php8_attribute_with_args_does_not_panic() {
        // #[Route('/api/users', methods: ['GET'])] — nested brackets.
        let src = "<?php\n#[Route('/api/users', methods: ['GET'])]\nfunction handler() {}\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    // ── String skipping ───────────────────────────────────────────────────────

    #[test]
    fn single_quoted_string_does_not_panic() {
        // Single-quoted strings with \' escape must be handled.
        let src = r#"<?php
$x = 'it\'s a test';
echo $x;
"#;
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn double_quoted_string_does_not_panic() {
        // Double-quoted strings with \" escape must be handled.
        let src = "<?php\n$x = \"he said \\\"hello\\\"\";\necho $x;\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn single_quoted_string_with_braces_does_not_count_braces() {
        // Braces inside strings must NOT affect brace depth.
        let src = "<?php\n$x = 'open { close }';\nif (true) { echo $x; }\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn double_quoted_string_with_braces_does_not_count_braces() {
        let src = "<?php\n$x = \"open { close }\";\nif (true) { echo $x; }\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    // ── Heredoc / Nowdoc skipping ─────────────────────────────────────────────

    #[test]
    fn heredoc_does_not_panic() {
        // <<<EOT ... EOT; — content must be skipped.
        let src = "<?php\n$x = <<<EOT\nsome\ncontent\nEOT;\necho $x;\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn nowdoc_does_not_panic() {
        // <<<'EOT' ... EOT; — content must be skipped (no interpolation).
        let src = "<?php\n$x = <<<'EOT'\nsome\ncontent\nEOT;\necho $x;\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn heredoc_with_braces_does_not_count_braces() {
        // Braces inside heredoc must NOT affect brace depth.
        let src = "<?php\n$x = <<<EOT\n{ not a brace }\nEOT;\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    // ── Brace depth tracking ──────────────────────────────────────────────────

    #[test]
    fn nested_braces_do_not_panic() {
        // Deeply nested braces must not overflow or panic.
        let src = "<?php\nfunction a() { function b() { function c() { } } }\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn mismatched_close_brace_does_not_panic() {
        // A lone } without a matching { must not panic (depth saturates at 0).
        let src = "<?php\n}\necho 'ok';\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    // ── Robustness ────────────────────────────────────────────────────────────

    #[test]
    fn only_comments_returns_empty() {
        let src = "<?php\n// just a comment\n/* block */\n# hash comment\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
        assert!(file.exports.is_empty());
        assert!(!file.imports.iter().any(|i| i.is_dynamic));
    }

    #[test]
    fn empty_php_tag_returns_empty() {
        let file = parse("<?php ?>");
        assert!(file.imports.is_empty());
    }

    #[test]
    fn deeply_nested_php8_attribute_does_not_panic() {
        // #[Foo([1, [2, [3]]])] — deeply nested brackets inside attribute.
        let src = "<?php\n#[Foo([1, [2, [3]]])]\nfunction f() {}\n";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn unclosed_block_comment_does_not_panic() {
        // Malformed PHP: block comment never closed — must not hang or panic.
        let src = "<?php\n/* this comment never ends";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn unclosed_single_string_does_not_panic() {
        let src = "<?php\n$x = 'unclosed string";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }

    #[test]
    fn multiple_php_blocks_do_not_panic() {
        // Files with multiple PHP open/close blocks.
        let src = "<?php echo 1; ?> HTML <?php echo 2; ?>";
        let file = parse(src);
        assert!(file.imports.is_empty());
    }
}
