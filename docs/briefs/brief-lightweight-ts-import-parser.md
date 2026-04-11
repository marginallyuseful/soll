# Brief: Lightweight TypeScript Import/Export Parser

## Problem

The `filescope-parser` crate depends on 5 `oxc_*` crates (pinned at `=0.123.0`) which pull in ~160 transitive dependency lines. OXC is a full-featured JavaScript/TypeScript parser that builds a complete AST — but FileScope only reads **module-level static import/export statements**. We parse the entire program (expressions, statements, control flow, class bodies, etc.) only to iterate `program.body` and match on `ImportDeclaration`, `ExportNamedDeclaration`, `ExportDefaultDeclaration`, and `ExportAllDeclaration`.

### Costs of the current approach

1. **Dependency weight**: 5 oxc crates → ~160 transitive deps. Pinned exact versions create upgrade friction (all 5 must move together). OXC's rapid release cadence (0.123.0) means frequent version bumps.
2. **Compile time**: OXC's AST types are large (40+ expression variants, 30+ statement variants). Generic monomorphisation and proc-macro expansion (`oxc_ast_macros`) add compile-time cost.
3. **Binary size**: The full AST type system, parser tables, and allocator infrastructure are linked even though we discard 95%+ of the parsed structure.
4. **Coupling**: API surface changes in OXC (e.g. `Argument` inheriting `Expression` variants, `ImportOrExportKind` enums) require parser crate updates even when our extraction logic hasn't changed.
5. **Allocation overhead**: OXC's arena allocator builds the complete AST in memory. We then walk it and extract interned IDs + spans, discarding the arena. For our use case, most of that allocated AST is waste.

## Opportunity

TypeScript's module-level import/export syntax is a **small, well-defined grammar subset**. A purpose-built parser could:

- **Skip everything that isn't `import`/`export`** — non-import/export content is skipped by scanning forward for the next top-level `import`/`export` keyword or EOF
- **Avoid building an AST** — extract `ImportRecord`/`ExportRecord` directly during parsing, zero intermediate representation
- **Use zero allocations for the common path** — specifier strings are slices of the input, interned immediately; no owned `String`s or arena nodes needed
- **Achieve sub-microsecond parse times for small files** — since we're scanning a fraction of the file

### What oxc does well that we'd replicate

OXC's approach to import/export parsing provides the design template:

1. **Lexer-first architecture**: tokenise → then parse. Tokens carry spans (byte offsets). This is the right architecture for our subset too.
2. **Best-effort recovery**: OXC continues past parse errors. Our parser should do the same — skip to the next top-level `import`/`export` keyword on error, collect diagnostics, return partial results.
3. **Span tracking**: Every extracted token carries byte-offset spans. We need this for diagnostics and source mapping.

### Honest complexity assessment: parser is minimal, lexer is nearly full

The **parser** (import/export statement grammar) is small. But the **lexer** must handle the full TypeScript lexical grammar to correctly skip non-import/export code. Specifically, to find the next top-level `import`/`export` keyword, the lexer must:

- **Track brace depth** (`{`/`}`) to distinguish top-level keywords from those inside function/class bodies
- **Skip string literals** (`'...'`, `"..."`) to avoid counting braces or matching `import`/`export` inside strings
- **Skip template literals** (`` `...${expr}...` ``) including nested template expressions
- **Skip comments** (`//` line, `/* */` block) to avoid false keyword matches
- **Skip regex literals** (`/pattern/flags`) to avoid `/` being misread as division vs regex — this requires some parser context (preceding token type)

This is still a significant win over OXC (no AST allocation, no expression/statement/type parsing, ~20 token variants vs 100+), but the lexer is not trivial.

## Scope of the grammar subset

### Must parse (static module-level)

```
// Imports
import './side-effect'
import defaultExport from './mod'
import { named } from './mod'
import { named as alias } from './mod'
import * as namespace from './mod'
import defaultExport, { named } from './mod'
import defaultExport, * as namespace from './mod'
import type { Foo } from './types'
import type defaultExport from './types'

// Exports — clause form
export { a, b }
export { a as b }
export { type Foo, bar }           // per-specifier inline type modifier
export type { Foo }

// Exports — re-exports
export { a, b } from './mod'
export { a as b } from './mod'
export * from './mod'
export * as ns from './mod'
export type { Foo } from './mod'
export type * from './mod'
export type * as ns from './mod'

// Exports — inline declarations (extract declared name, skip body/initializer)
export default expression          // → ExportKind::Default, skip to next import/export or EOF
export default function name() {}  // → name, skip to next import/export or EOF
export default class Name {}       // → name, skip to next import/export or EOF
export const x = ...               // → x, skip to next import/export or EOF
export let x = ...                 // → x, skip to next import/export or EOF
export var x = ...                 // → x, skip to next import/export or EOF
export function name() {}          // → name, skip to next import/export or EOF
export class Name {}               // → name, skip to next import/export or EOF
export interface Name {}           // → name, skip to next import/export or EOF
export type Name = ...             // → name, skip to next import/export or EOF
export enum Name {}                // → name, skip to next import/export or EOF
export const { a, b } = ...       // → destructured names (currently not extracted; acceptable to skip)

// Decorators before exports
@decorator export class Foo {}     // skip @decorator (balanced parens), then parse export
@decorator export default class {} // same

// Hashbang
#!/usr/bin/env node                // skip if first line
```

### Explicitly out of scope

- **Dynamic imports** (`import('./path')`) — requires full-file AST walking or token-pattern matching with false-positive risk (`{ import: ('./foo') }`). Dropped to keep the parser provably correct.
- `require()` / `module.exports` (ESM-only per concept.md)
- CommonJS patterns
- Any expression evaluation or type checking
- Full statement/expression parsing
- `export =` and `import = require()` (TypeScript legacy namespace patterns)

## Design sketch

### Architecture: Lexer + statement-level parser

```
┌──────────────────────────────────────────────────┐
│                  Source bytes                      │
│  &[u8] / &str                                     │
└────────────────────┬─────────────────────────────┘
                     │
            ┌────────▼────────┐
            │     Lexer       │
            │  Token + Span   │
            │  (keyword-aware)│
            └────────┬────────┘
                     │
          ┌──────────▼──────────┐
          │  Module Statement   │
          │  Parser             │
          │                     │
          │  import → ImportRec │
          │  export → ExportRec │
          │  other → skip to    │
          │    next import/     │
          │    export or EOF    │
          └──────────┬──────────┘
                     │
            ┌────────▼────────┐
            │   ParsedFile    │
            │  (imports,      │
            │   exports)      │
            └─────────────────┘
```

### Lexer tokens (minimal set)

The lexer only needs to distinguish:

| Token | Examples |
|-------|---------|
| `Import` | `import` keyword |
| `Export` | `export` keyword |
| `From` | `from` keyword |
| `As` | `as` keyword |
| `Default` | `default` keyword |
| `Type` | `type` keyword (contextual) |
| `Const` / `Let` / `Var` | declaration keywords |
| `Function` | `function` keyword |
| `Class` | `class` keyword |
| `Interface` | `interface` keyword |
| `Enum` | `enum` keyword |
| `StringLiteral` | `'...'` or `"..."` (the specifier) |
| `Ident` | any identifier |
| `Star` | `*` |
| `Comma` | `,` |
| `LBrace` / `RBrace` | `{` / `}` |
| `LParen` / `RParen` | `(` / `)` |
| `Semicolon` | `;` |
| `At` | `@` (decorator prefix) |
| `Hash` | `#` (hashbang detection) |
| `EOF` | end of input |

That's ~22 token variants vs OXC's 100+.

### Key parsing strategies

1. **Hashbang**: If the file starts with `#!`, skip to end of line.

2. **Decorator handling**: When `@` is encountered at the top level, skip the decorator expression (identifier chain with `.` separators + optional balanced parentheses), then expect `export`.

3. **Import/export parsing**: Parse the full grammar for `import` and `export` statements as described in the scope section. Extract `ImportRecord`/`ExportRecord` directly — no intermediate AST.

4. **`type` keyword disambiguation**: `export type` is a type-only export when followed by `{`, `*`, or an identifier that is followed by `=` (type alias). `export const type = ...` treats `type` as a binding name. The lookahead is bounded — at most 2 tokens.

5. **Per-specifier type modifiers**: `export { type Foo, bar }` — inside an export clause, `type` before a specifier name marks that individual specifier as type-only.

6. **Skip-to-next strategy**: After extracting the declared name from `export function name`, `export class Name`, `export default ...`, etc., **skip forward to the next top-level `import`/`export` keyword or EOF**. "Top-level" means brace depth == 0. This eliminates ASI complexity entirely — we never need to detect where a statement ends, only where the next import/export begins.

7. **Brace-depth tracking during skip**: The lexer counts `{`/`}` nesting during skip mode to ensure we only match `import`/`export` at brace depth 0. The lexer must correctly handle strings, template literals, comments, and regex literals to avoid miscounting braces inside them.

8. **String/template literal skipping**: `'...'`, `"..."`, and `` `...${...}...` `` are consumed as opaque tokens. Template literal expressions can contain nested template literals, so `${` increments a template depth counter. Escape sequences (`\'`, `\"`, `\\`, `\``) are handled to avoid premature termination.

9. **Comment skipping**: `//` to end-of-line and `/* ... */` block comments are consumed in the lexer. No tokens are emitted.

10. **Regex literal detection**: `/` could be division or the start of a regex. For skip mode this doesn't matter much (we're just counting braces), but a regex containing `{` would miscount. Heuristic: `/` after `)`, `]`, identifier, or number literal is division; otherwise it's a regex. This matches the standard approach used by syntax highlighters and minifiers.

### Error recovery

On unexpected tokens during import/export parsing:
1. Emit a diagnostic with the current span
2. Skip forward to the next top-level `import`/`export` keyword or EOF
3. Continue parsing

This is simpler and more robust than ASI-based recovery — the skip target is unambiguous.

## Risks and mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| **`type` is contextual** (`export type` vs `export const type = ...`) | Wrong parse of `type` keyword | Bounded lookahead (2 tokens). `type` + `{`/`*`/identifier-then-`=` = keyword; otherwise identifier. |
| **Regex vs division ambiguity** | Miscounted braces during skip (`/regex with {/`) | Standard heuristic: `/` after `)`, `]`, ident, number = division; otherwise regex. Same approach as terser/esbuild. |
| **Template literal nesting** | Miscounted braces in `` `${`nested`}` `` | Template depth counter: `${` pushes, `}` at template depth pops. Well-understood algorithm. |
| **Decorators with complex expressions** | `@foo.bar(arg)` not skipped correctly | Skip ident chain (`.`-separated), then optional balanced parens. No need to parse the argument expression — just match parens. |
| **New TS syntax in import/export position** | Parser falls behind | Much smaller grammar surface than full TS. Most TS evolution is in type syntax and expressions, which we skip entirely. |
| **Performance vs OXC** | Custom parser is slower | Unlikely — OXC parses the full AST. Our parser does strictly less work. Benchmark to verify. |
| **No dynamic import support** | Regression from current parser | Accepted trade-off. Dynamic imports are a secondary signal (the static import graph covers the primary use case). Could be added back later via a separate pass if needed. |

## Evaluation criteria

Before committing to a custom parser, we should prototype and measure:

1. **Correctness**: Run against the existing parser test suite (~30 tests in `typescript.rs` + integration tests in `import_tests.rs`, `export_tests.rs`, `tsx_tests.rs`, `edge_case_tests.rs`). The custom parser must produce identical `ParsedFile` output for all cases (excluding `dynamic_imports` which are dropped).

2. **Correctness at scale**: Run against the OSS test suite repos (swr, jest-monorepo). The graph built from custom-parser output must match the graph from OXC-parser output file-for-file (for static import edges).

3. **Performance**: Benchmark parse time per file on a representative corpus (swr repo: ~200 files, jest repo: ~1000 files). Target: equal or faster than OXC for import/export extraction.

4. **Compile time**: Measure `cargo build -p filescope-parser` with OXC vs custom. Target: measurable improvement.

5. **Binary size**: Measure the parser crate's contribution to the final binary. Target: measurable reduction.

6. **Dependency count**: Target: zero external dependencies beyond `filescope-core`.

## Benchmarking strategy

### What to measure

| Metric | How | Baseline |
|--------|-----|----------|
| **Parse throughput** (files/sec, MB/sec) | `criterion` benchmark, per-file and batched | OXC `parse_typescript()` on same input |
| **Parse latency** (p50/p99 per file) | `criterion` with individual file samples | OXC on same files |
| **Cold compile time** | `cargo build -p filescope-parser --timings` after `cargo clean -p filescope-parser` | OXC-based crate |
| **Incremental compile time** | Touch `src/lib.rs`, rebuild | OXC-based crate |
| **Binary size contribution** | `cargo bloat --crates -p filescope-parser` or `cargo bloat --crates -p filescope-cli` | OXC-based build |
| **Dependency count** | `cargo tree -p filescope-parser -e no-dev \| wc -l` | 162 lines (current) |
| **Peak memory** | `/usr/bin/time -l` on a batch parse of the jest corpus | OXC on same corpus |

### Corpus

Use real-world TypeScript files to avoid micro-benchmark distortion:

1. **swr** (~200 files) — small library, mostly clean ESM
2. **jest** (~1000 files) — large monorepo, diverse import patterns, re-exports, type-only imports
3. **Synthetic worst-cases** — files with many imports (100+), deeply nested export-default expressions, decorator chains, files where all imports are at the end (not top)

The OSS repos are already cached in `packages/jest/tests/.oss-cache/`.

### Benchmark harness

Add a `benches/` directory to `crates/parser/` using `criterion`:

```rust
// benches/parse_bench.rs
fn bench_parse_swr(c: &mut Criterion) {
    let files = collect_ts_files("path/to/swr");
    let sources: Vec<(String, bool, bool)> = files.iter()
        .map(|f| (std::fs::read_to_string(f).unwrap(), is_tsx(f), is_dts(f)))
        .collect();

    c.bench_function("swr_all_files", |b| {
        b.iter(|| {
            let mut interner = Interner::new();
            let mut diags = DiagnosticBag::new();
            for (source, tsx, dts) in &sources {
                parse_typescript(source, file_id, *tsx, *dts, &mut interner, &mut diags);
            }
        })
    });
}
```

Run both implementations on the same corpus with the same harness. The custom parser replaces `parse_typescript()` with an identical signature (minus `dynamic_imports` in the output).

### Decision gate

Ship the custom parser if **all** of the following hold:

1. Zero correctness regressions on the existing test suite (static imports/exports)
2. Zero correctness regressions on OSS integration tests (static import graph edges)
3. Parse throughput ≥ OXC (not slower)
4. Measurable improvement in at least one of: compile time, binary size, or dependency count
5. Total implementation ≤ ~1500 lines of Rust (lexer + parser + tests) — if it grows beyond this, the complexity benefit over OXC diminishes

## Alternatives considered

### 1. Keep OXC, accept the costs
**Pro**: Battle-tested, actively maintained, zero correctness risk.
**Con**: Permanent coupling to a fast-moving external project. Version pin friction. Unnecessary work parsing full ASTs.
**Verdict**: Acceptable if the costs remain small. But OXC's rapid churn (123 versions) suggests maintenance burden will grow.

### 2. Use `swc_ecma_parser` instead of OXC
**Pro**: More stable API, widely used.
**Con**: Even heavier dependency. Same fundamental issue — full AST parser for a subset problem.

### 3. Regex-based extraction
**Pro**: Zero dependencies, trivially simple.
**Con**: Fragile. Cannot handle multiline imports, comments, string literals containing `import`, nested braces in re-exports. Not a serious option for production.

### 4. Use `tree-sitter-typescript` (original approach per docs)
**Pro**: Incremental parsing, fault-tolerant by design.
**Con**: C dependency (tree-sitter runtime), grammar maintenance (the reason we moved to OXC). Still parses the full file.

### 5. Custom lexer + purpose-built statement parser (this proposal)
**Pro**: Minimal dependencies, minimal work per file, complete control over the grammar subset, fast compile times.
**Con**: Implementation effort, correctness risk during development, maintenance burden for new TS syntax.
**Verdict**: Worth exploring. The grammar subset is small and stable. The existing test suite provides a strong correctness oracle.

## Suggested next steps

1. **Spike**: Build a minimal lexer that tokenises a `.ts` file and extracts all import statements. Benchmark against OXC on the swr corpus. This validates the performance hypothesis with minimal investment.

2. **Expand**: If the spike shows promise, add export parsing (all forms including inline type modifiers, decorators, hashbang). Run against the full test suite.

3. **Validate**: Run the OSS integration tests (`pnpm --filter @file-scopr/jest test:oss`) with the custom parser swapped in. Compare static import graph edges.

4. **Benchmark**: Run the full benchmark suite (throughput, compile time, binary size, memory). Compare against decision gate criteria.

5. **Decide**: Ship custom parser or stay with OXC based on data.
