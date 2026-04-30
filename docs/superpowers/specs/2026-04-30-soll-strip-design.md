# `soll strip` — Design

## Goal

Given a TypeScript/TSX file and its prior version, produce a single output file: the *after* content, but with byte ranges that contain only formatter, trivia, or (optionally) comment changes reverted to the *before* bytes.

The output is a regular file — not a diff. Callers can write it back to disk, feed it to an LLM, or compare its hash to the before file to classify the change.

## Use cases

- **LLM/agent input.** Strip auto-formatter churn so the model reads only the meaningful edits, keeping context small and focus tight.
- **Refactor classification.** When the stripped output equals the before file byte-for-byte, the change was purely formatter noise. Caller hashes both to decide.
- **Auto-formatter cleanup.** Reverse incidental rewrites from oxfmt / prettier / etc. so a PR shows only what the author intended.

## Non-goals (v1)

- **Diff output.** No cleaned unified diff. Callers run `diff before.ts stripped.ts` if they want one.
- **Languages beyond TS/TSX.** Rust / Kotlin / PHP are deferred. The crate boundary admits them.
- **Semantic-equivalence stripping.** No "if/else return ↔ early return", no "ternary ↔ if/else", no "let ↔ const". Slippery, hard to bound, scary failure modes.
- **Multi-file batch processing in one invocation.** Caller loops; soll's existing parallelism lives one layer above.
- **Move detection.** A function moved verbatim from one location to another is treated as a delete + insert.
- **Rename handling.** A path renamed between before and after must be resolved by the caller via `--before <old-path>`.
- **napi exposure.** CLI is enough for v1 consumers.

## Stripping levels

Three levels of "non-essential" change. Per earlier brainstorming, levels 1 and 2 are always-on; level 3 is a flag.

| Level | What's stripped | Default |
|-------|-----------------|---------|
| 1 | Whitespace, blank lines, line endings, BOM | always on |
| 2 | Formatter equivalents: quote style, trailing commas, optional parens, semicolon vs ASI, line-wrap-only | always on |
| 3 | Comment-only changes (any comment ranges that differ between before and after) | `--strip-comments` |

Levels 4 (reorderings) and 5 (semantic equivalents) are out of scope.

## CLI

```
soll strip <path>
  --base <ref>           Before-source = git show <ref>:<path>; default: HEAD
  --before <path>        Explicit before-file (overrides --base)
  --strip-comments       Opt in to level-3 stripping
  --output <path>        Default: stdout
  --format <json|raw>    Default: raw
```

`<path>` is the after-file (working-tree mode). It is required and is also the path used to look up the before-source under `--base` unless `--before` overrides.

### `raw` format

Writes the stripped file bytes directly to stdout (or `--output`). Fast path for piping into other tools.

### `json` format

Wraps the output in soll's standard CLI envelope:

```json
{
  "ok": true,
  "data": {
    "path": "src/foo.ts",
    "stripped": "<utf-8 file contents>",
    "essentialBytes": 142,
    "totalBytes": 4096
  },
  "errors": [],
  "timing": { "totalMs": 12, "parseMs": 8, "diffMs": 3, "emitMs": 1 }
}
```

`essentialBytes` is the sum of byte-range lengths emitted from the *after* file. `totalBytes` is the length of the stripped output. Caller compares the stripped output's hash to the before file to classify (refactor / formatter-only / essential).

## Algorithm

Five stages.

```
1. Parse before & after  →  CST pair (tree-sitter, reusing crates/parser)
2. Build canonical view  →  AST projection: drop trivia, normalize formatter equivalents, optionally drop comments
3. Pair-walk             →  walk both canonical views in lock-step, classifying each subtree as "same" or "different"
4. Map back to bytes     →  for each "same" subtree, record the corresponding byte range in the after file
5. Emit                  →  reconstruct the output file: "same" ranges use before bytes; everything else uses after bytes
```

### Stage 1: Parse

Both sides are parsed with the existing `crates/parser` tree-sitter pipeline (TS or TSX grammar selected from extension). Tree-sitter `ERROR` nodes anywhere in either tree cause a hard bail with `STRIP_PARSE_FAILED`.

### Stage 2: Canonical view

A function from CST node → canonical token stream. The stream is what the pair-walk operates on. Each canonical token records the byte range of the originating CST node so stage 4 can map back.

Normalization rules for v1 TypeScript:

- **Quotes.** `'foo'`, `"foo"`, and template literals with no expressions all canonicalize to the same string token (the literal value, no quoting).
- **Trailing commas.** Presence/absence of a trailing comma in array, object, parameter, argument, named-import, or type-parameter lists is dropped.
- **Optional parens.** Single arrow-fn parameter `(x) => ...` ≡ `x => ...`. Single-operand grouping parens that the grammar represents as `parenthesized_expression` around an inner expression of the same precedence are dropped.
- **Semicolons.** Trailing statement semicolons are dropped; ASI vs explicit are equivalent.
- **Line-wrap.** A multi-line call expression vs single-line call expression with identical argument list canonicalizes to the same token sequence.
- **Trivia.** Whitespace, blank lines, line endings, BOM dropped.
- **Comments.** Dropped only when `--strip-comments` is set.

### Stage 3: Pair-walk

The core algorithm. At each level of the paired canonical trees:

- If two nodes have the same canonical type and (for leaves) same canonical value, mark "same" and recurse pairwise into children.
- For variadic children (statement lists, named-import lists, struct-field lists), align children with **Patience-style longest-common-subsequence** on canonical-typed children. Matched pairs recurse. Unmatched children are essential changes.
- A leaf-level inequality walks back up to the smallest CST ancestor whose byte range covers only that leaf in the after file. That ancestor's range is recorded as the granularity to emit at.

Result: a sorted, non-overlapping list of byte ranges in the after file that are "essential".

### Stage 4: Map back to bytes

Two outputs from stage 3:

- The list of essential byte ranges in the *after* file.
- A pairing map: for each canonical "same" CST node in the after file, the byte range of its paired CST node in the before file.

The output algorithm walks the after file linearly. At each position:

- If the position is inside an essential range → emit the after byte.
- Otherwise → find the smallest "same" CST node whose range contains this position; map to the paired before-node's byte range; emit the corresponding before byte. (When multiple same nodes nest, the deepest match gives the tightest before-byte mapping.)
- If there is no paired before node (genuinely new code in a region that has no before counterpart — e.g. a wholly new function body), emit the after byte.

This preserves the original *before* style verbatim wherever the AST is unchanged, while inserting the after bytes wherever the AST changed.

### Stage 5: Emit

Pure I/O. Write bytes to `--output` or stdout. In `json` format, the stripped bytes are placed in `data.stripped` as a UTF-8 string. Non-UTF-8 inputs are rejected at stage 1 (see Failure modes), so encoding inside JSON is never an issue.

## Correctness properties

- **Pure formatter change ⇒ output equals before.** If both files canonicalize to identical token streams, no essential ranges exist; emit picks before bytes everywhere; output is the before file byte-for-byte.
- **Pure essential change ⇒ output equals after.** If every region is essential, the output equals the after file.
- **No partial results on parse error.** If either side has tree-sitter `ERROR` nodes, no output file is produced.
- **Encoding preservation.** Output preserves the before file's line endings and BOM in unchanged regions; uses after's in essential regions.

## Failure modes

| Case | Behavior |
|------|----------|
| New file (no `before` in git, no `--before`) | Emit after verbatim. `essentialBytes == totalBytes`. |
| Pure formatter change | Output equals before file byte-for-byte. `essentialBytes == 0`. |
| Either side has tree-sitter `ERROR` nodes | `STRIP_PARSE_FAILED` diagnostic, no output file. |
| File renamed | Out of v1 scope. Caller resolves rename and passes `--before <old-path>`. |
| Non-UTF-8 file | `STRIP_INVALID_ENCODING` diagnostic, no output file. |
| CRLF vs LF line endings differ | Treated as trivia; output uses before-side line endings in unchanged regions. |
| BOM differs | Treated as trivia; preserve before-side. |
| Same canonical content, different tree depth | Pair-walk equalizes at the smallest covering ancestor whose canonical token streams match. |
| Identifier rename | Essential — caught at leaf level by canonical inequality. |
| Function moved verbatim | Treated as delete + insert. No move detection. |

## Crate & module layout

New crate: `crates/strip/`.

```
crates/strip/
├── Cargo.toml
├── README.md                       # required per coding conventions
├── src/
│   ├── lib.rs                      # public API: strip(before, after, options) -> StripOutput
│   ├── canonical.rs                # CST → canonical view (formatter normalization)
│   ├── pair_walk.rs                # tree alignment, essential-range collection
│   ├── lcs.rs                      # Patience LCS for variadic lists
│   ├── emit.rs                     # byte mapping + output reconstruction
│   ├── error.rs                    # source-located errors per soll convention
│   └── language/
│       ├── mod.rs                  # Language trait
│       └── typescript.rs           # TS/TSX canonicalization rules (only impl in v1)
└── tests/
    └── snapshot/                   # before.ts / after.ts / expected.ts triples
```

Crate dependencies: `core` (shared types, errors, RootRelativePath) and `parser` (tree-sitter parsing). Not on `discovery`, `resolver`, `graph`, `facts`, or `store` — stripping is a pure local operation.

### Public API

```rust
pub fn strip(
    before: &[u8],
    after: &[u8],
    options: &StripOptions,
) -> Result<StripOutput, StripError>;

pub struct StripOptions {
    pub language: Language,
    pub strip_comments: bool,
}

pub struct StripOutput {
    pub bytes: Vec<u8>,
    pub essential_byte_count: u64,
    pub total_byte_count: u64,
}
```

### Language trait

The seam future Rust / Kotlin / PHP support plugs into. v1 ships only the TypeScript impl, handling both `.ts` and `.tsx` via grammar selection.

```rust
pub trait Language {
    fn parse(&self, source: &[u8]) -> Result<Tree, ParseError>;
    fn canonicalize(&self, node: &Node, source: &[u8]) -> CanonicalToken;
    fn is_formatter_equivalent(&self, a: &CanonicalToken, b: &CanonicalToken) -> bool;
    fn is_comment(&self, node: &Node) -> bool;
}
```

### CLI integration

`crates/cli/` adds a `strip` subcommand that:

1. Resolves the before-source from `--before` or `git show <base>:<path>`.
2. Reads the after-source from disk.
3. Detects language from extension; errors on unsupported.
4. Calls `strip::strip(...)`.
5. Writes raw bytes to stdout / `--output`, or the JSON envelope when `--format=json`.

## Test strategy

Layered per `docs/test-strategy.md`.

- **Unit tests per module.**
  - `canonical.rs` — quote normalization, trailing comma equivalence, paren equivalence, semicolon ASI, line-wrap.
  - `lcs.rs` — Patience LCS correctness on synthetic sequences.
  - `pair_walk.rs` — small hand-rolled paired trees.
  - `emit.rs` — byte-range merge with synthetic ranges.

- **Snapshot tests** in `crates/strip/tests/snapshot/`. Each scenario is a directory with `before.ts`, `after.ts`, `expected.ts`, optional `flags.json`. The harness runs `strip` and asserts the output equals `expected.ts`. Categories:
  - `formatter_only/` — whitespace, quotes, trailing commas, parens, wrap. Expected = before.
  - `comments_only/` — comment additions/removals with and without `--strip-comments`.
  - `essential/` — identifier renames, statement edits, literal value changes. Expected = after in those ranges, overlaid on before everywhere else.
  - `mixed/` — formatter churn around an essential edit. Expected: original style preserved, only the meaningful range updated.
  - `error/` — parse errors, encoding issues. Expected: structured diagnostic, no output file.

- **Integration test** in `crates/integration-tests/`. End-to-end CLI: stage two file versions in a temp git repo, invoke `soll strip --base HEAD <path>`, check stdout bytes and exit code.

- **Property test (nice-to-have).** Generate random TS-ish ASTs, render with random formatting choices per side, assert `strip(before, after).bytes == before.bytes` for the round-trip "purely formatter" property.

The full set runs under `cargo xtask verify`.

## Risks

| Risk | Mitigation |
|------|-----------|
| Tree-sitter grammar drift produces `ERROR` nodes on cutting-edge syntax | Documented bail-out; same patching path as the existing parser crate. |
| Patience LCS misalignment on heavily-edited variadic lists | Bounded scope of "essential" ranges — over-emitting is safe (output stays correct, just less stripping). |
| Byte-mapping fails when paired CST nodes have different inner shapes (e.g. tree depth differs but tokens match) | Pair-walk equalizes at the smallest covering ancestor whose canonical streams match; that ancestor's full range is the unit of mapping. |
| Future language support adds canonicalization rules that conflict with the trait | Each language owns its own canonical rules; trait is intentionally narrow. |

## Open questions

None. Defaults selected:

- `--base` defaults to `HEAD`. Caller passes `--base origin/main` for PR-level comparison.
- No `classification` field in the JSON envelope. Caller hashes the output and compares to before for the same signal.
- TS/TSX only in v1. Rust / Kotlin / PHP deferred.
