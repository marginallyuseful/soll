# soll-parser

Source file parsing for multiple languages.

## Why this crate exists

Soll needs to extract static import and export declarations from source files without a full compilation step. This crate provides lightweight, language-specific parsers that produce a uniform output format consumed by the graph builder.

## Architecture position

```
source files
    │
    ▼
soll-parser
    ├── TypeScript/TSX  — custom lexer (no tree-sitter)
    ├── Kotlin          — tree-sitter-kotlin-ng
    ├── Rust            — tree-sitter-rust
    ├── PHP             — custom byte-level lexer
    └── GitHub Actions  — YAML parser
    │
    ▼
soll-facts / soll-graph
```

Upstream: source files on disk (via `soll-core` VFS)
Downstream: `soll-facts`, `soll-graph`, `soll-resolver`

## Supported languages

| Language | Parser strategy | Why |
|---|---|---|
| TypeScript/TSX | Custom lexer | Fast; only needs import/export structure, not a full AST |
| Kotlin | tree-sitter | Complex grammar; tree-sitter handles edge cases well |
| Rust | tree-sitter | `use`/`mod` declarations need accurate nesting |
| PHP | Byte-level lexer | `use`/`require`/`include` statements are positional |
| GitHub Actions | YAML + custom | Extracts workflow file references |

## How to use

All parsers implement the `LanguageParser` trait:

```rust
use soll_parser::{TypeScriptParser, LanguageParser};

let parser = TypeScriptParser;
let result = parser.parse(source_code, file_path);
// result.imports, result.exports, result.errors
```

For TypeScript specifically, there's also a direct function:

```rust
use soll_parser::parse_typescript;
let result = parse_typescript(source_code);
```

## How to develop

```bash
cargo nextest run -p soll-parser
cargo xtask verify --filter parser
cargo xtask verify
```
