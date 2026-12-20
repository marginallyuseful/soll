# Brief: CLI Output Quality & Parsing Performance

## Problem Statement

Three issues observed when running `soll affected` against a real-world monorepo (~926 files):

### 1. Absolute paths in output

All paths in the JSON response (`files`, `testFiles`, `changedFiles`) are absolute:

```json
"/Users/mario/Development/work/github/apps/automerge/src/infra/automerge-infra.ts"
```

**Expected:** git-root-relative paths (matches concept.md guarantee and tech-strategy.md spec):

```json
"apps/automerge/src/infra/automerge-infra.ts"
```

**Root cause:** `FileNode.path` is a `PathBuf` populated via `fact.path.to_path(root)` in `BaseGraphBuilder::build` (`crates/graph/src/base_build.rs:42`), which reconstructs the absolute path from the `RootRelativePath`. Downstream code (`main.rs:271`, `main.rs:281`) calls `node.path.to_string_lossy()` — emitting the absolute path. The `explain.rs:resolve_path` function compensates by stripping the root, but the `affected` and `inspect` simple paths do not.

**Design fix:** Change `FileNode.path` from `PathBuf` to `RootRelativePath`. This enforces the invariant at the type level. All consumers already expect root-relative strings; the few that need absolute paths (e.g. `inspect_file` normalization) can reconstruct via `to_path(root)`.

### 2. Diagnostics missing file and location

Parse errors emit:

```json
{"code":"DIAGNOSTIC","message":"syntax error"}
```

**Expected:**

```json
{"code":"DIAGNOSTIC","message":"syntax error","file":"libs/foo/src/bar.ts","line":42,"column":5}
```

**Code of a Python report:** `soll affected` gives the name of the diagnostic code (for example `UNRESOLVED_IMPORT`) and its `help` text only to a report of the Python and pytest pipeline. Such a report names a Python file or a pytest configuration file. All other diagnostics keep the code `DIAGNOSTIC` and no `help`, in `affected`, `inspect` and `check`.

**Root cause (file):** `collect_parse_errors` in `crates/parser/src/typescript.rs:606` creates diagnostics without `.with_file()`. The file path is known only in the caller (`extract_file_fact` in `crates/facts/src/extract.rs:88`), which does not attach it to parser diagnostics.

**Root cause (line/column):** Parse error diagnostics carry `Span { start, end }` (byte offsets), but the CLI mapping (`main.rs:214-226`) ignores `d.span` entirely — it sets `line: None, column: None`.

**Design fix:**
- `extract_file_fact` must iterate diagnostics produced by the parser call and attach the root-relative file path via `.with_file()`.
- The CLI diagnostic mapper must convert `d.span` byte offsets to 1-based line:column using the source content, or use tree-sitter's `node.start_position()` to provide row/column directly from the parse error node.

### 3. Parsing performance (12s for 926 files)

The full pipeline takes ~14s total, ~12s attributed to parsing. This is ~13ms per file — far too slow for a tool that promises ms-level feedback.

**Root cause:**
1. **Sequential iteration** — `collect_facts` (`crates/facts/src/collection.rs:58`) processes files in a serial `for` loop. No parallelism.
2. **Per-file parser allocation** — `parse_typescript` (`crates/parser/src/typescript.rs:29`) creates a new `tree_sitter::Parser` and calls `set_language()` for every file. Parser objects can be reused.
3. **No rayon dependency** — despite tech-strategy.md specifying "Parallel file processing: Use rayon for parallel parsing", rayon is not in any `Cargo.toml`.

**Design fix (two complementary changes):**

#### A. Replace tree-sitter with oxc_parser

tree-sitter builds a full concrete syntax tree for every file — overkill when we only need imports/exports/test-cases. `oxc_parser` is a purpose-built Rust parser for TypeScript/TSX that is ~100-300x faster:

| Parser | Per-file (5 KiB TS) | 926 files (sequential) | Approach |
|--------|---------------------|----------------------|----------|
| tree-sitter (current) | ~1-13 ms | ~12,000 ms | Full CST + tree walk |
| oxc_parser | ~15-50 us | ~14-46 ms | Full AST, arena-allocated, SIMD-optimized |
| Custom hand-written scanner | ~3-10 us | ~3-9 ms | Lexer-only, no AST |

oxc is the right choice: full TS/TSX/JSX correctness with zero maintenance burden (actively maintained, used by Vite). A custom scanner would be faster but the 30ms→3ms difference is irrelevant when discovery alone takes 350ms.

The `oxc_module_lexer` crate provides an es-module-lexer-compatible API for import/export extraction. For test case detection (`describe`/`it`/`test` calls), walk the oxc AST with the `oxc_ast::Visit` trait.

The migration preserves the `ParsedFile` output type — all downstream code is unaffected.

#### B. Parallelize fact collection with rayon

- Add `rayon` to `crates/facts/Cargo.toml`.
- Split `collect_facts` into a parallel parse phase (using `rayon::par_iter`) and a sequential merge phase:
  1. **Parallel phase:** Each file is parsed independently with a per-parse oxc `Allocator` (cheap, stack-allocated). Each file gets its own local interner + diagnostics.
  2. **Sequential merge:** Iterate results, re-intern all strings from local interners into the shared interner (remapping `InternId`s), merge diagnostics, and insert into `FactsMap`.

**Combined performance target:** 926 files in <50ms (oxc ~30ms sequential, ÷8 cores ≈ <10ms for parsing, plus merge overhead).

### 4. Timing visibility

The current `timing` object lumps everything into `parseMs` — useless for diagnosis. Replace with granular per-phase timing:

- `discoveryMs` — git ls-files + git diff
- `topologyMs` — package.json workspace parsing
- `factsMs` — parse + fact extraction
- `baseGraphMs` — FactsMap → graph nodes
- `specifierReducers` — `{ totalMs, items: [{ name, ms }] }` (ExtensionProbe, Workspace)
- `graphReducers` — `{ totalMs, items: [{ name, ms }] }`
- `enrichmentReducers` — `{ totalMs, items: [{ name, ms }] }` (TestClassifier, ContentHash)
- `affectedMs` — BFS affected-set computation

## Scope

- Fix `FileNode.path` type from `PathBuf` to `RootRelativePath`
- Propagate file paths into parser diagnostics
- Convert byte-offset spans to line:column in CLI diagnostic output
- Replace tree-sitter with oxc_parser for ~100-300x per-file speedup
- Parallelize fact collection with rayon
- Add granular per-phase and per-reducer timing to CLI output

## Out of scope

- mmap-based file I/O (future optimization)
- Incremental/cached parsing (separate feature)
- Removing the tree-sitter vendor submodule (cleanup after migration is verified)
