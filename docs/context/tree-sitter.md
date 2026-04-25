# Tree-sitter Grammar

## Location

TypeScript grammar: `vendor/tree-sitter-typescript/` (git submodule).

Fork: `marionebl/tree-sitter-typescript:master` (upstream: `tree-sitter/tree-sitter-typescript`).

Referenced as a path dependency in `crates/parser/Cargo.toml`.

## How it works

The parser crate uses tree-sitter to parse TS/TSX files into syntax trees, then extracts import/export declarations by walking the tree. The grammar must support all syntax that appears in real-world TS/TSX files — missing syntax causes parse errors and triggers file-level fallback.

## Supported languages and their parsers

| Language | Parser | Source |
|----------|--------|--------|
| TypeScript/TSX | tree-sitter-typescript | `vendor/` submodule (fork) |
| Rust | tree-sitter-rust | crates.io |
| Kotlin | tree-sitter-kotlin-ng | crates.io |
| PHP | Custom byte-level lexer | `crates/parser/` |
| GitHub Actions | YAML parser (`serde_yaml`) | `crates/parser/` |

## Patching workflow

When new TS syntax causes parse failures:

1. Integration tests detect the failure (new syntax → parse error → test regression)
2. Edit grammar in `vendor/tree-sitter-typescript/`
3. Run `tree-sitter generate` to regenerate parser C code
4. Test with soll: `cargo xtask verify --filter parser`
5. Submit PR upstream to `tree-sitter/tree-sitter-typescript`
6. Rebase fork once upstream merges
7. Long-term: move to crates.io dependency once all patches land upstream

## Known patches

Grammar has been patched for: `satisfies` operator, `using`/`await using` declarations, `const` type parameters, variance modifiers (`in`/`out`).

## TypeScript scope

Parser handles ESM only (v1 scope). Supported constructs:
- Named, default, namespace, side-effect imports
- Named, default, wildcard re-exports
- Type-only imports (`import type`)
- Dynamic imports (literal specifiers only — non-literal → file-level fallback)

Not supported: CommonJS (`require()`), JSX in `.js` files (use `.jsx`).
