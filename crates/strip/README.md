# soll-strip

Strip non-essential edits (trivia, formatter noise, optionally comments) between two versions of a TypeScript/TSX file.

## Why this crate exists

`git diff` shows everything: a renamed identifier and a quote-style flip both look like changes. For LLM consumption and refactor classification we want the *meaningful* edits only — the after file rewritten as if the formatter never ran.

## Architecture position

```
before.ts ─┐
           ├─→ parse (tree-sitter) → canonical view → pair-walk → byte map → emit → stripped.ts
after.ts  ─┘
```

The crate has no graph or store dependencies — stripping is a pure local operation between two byte buffers.

## How to use

```rust
use soll_strip::{strip, Language, StripOptions};

let opts = StripOptions {
    language: Language::Typescript,
    strip_comments: false,
};
let output = strip(before_bytes, after_bytes, &opts)?;
std::fs::write("stripped.ts", &output.bytes)?;
```

## How to develop

- Run unit + snapshot tests: `cargo xtask verify --filter strip`
- Add a snapshot scenario: drop `before.ts`, `after.ts`, `expected.ts` (and optional `flags.json`) into `tests/snapshot/<category>/<scenario>/`.
