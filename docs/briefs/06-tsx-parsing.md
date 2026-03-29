# Feature Brief 06 — TSX Parsing Support

## Problem

The parser crate hardcodes `tree_sitter_typescript::LANGUAGE_TYPESCRIPT` for all files. This grammar
does not understand JSX/TSX syntax (`<Component />`, `<div>`, etc.), so `.tsx` files produce parse
errors. As a workaround, the integration test harness explicitly skips `.tsx` files
(`suite.rs:collect_ts_files`), and real-world repos lose coverage on a large fraction of their
source.

This contradicts the documented v1 scope ("TypeScript/TSX parsing") in `concept.md` and
`tech-strategy.md`. The underlying `tree-sitter-typescript` crate already ships a separate
`LANGUAGE_TSX` grammar — it just needs to be wired in.

---

## Desired outcome

```rust
// parser selects grammar based on file extension
parse_typescript(source, file_id, is_tsx, interner, diagnostics)
// is_tsx = true  → LANGUAGE_TSX
// is_tsx = false → LANGUAGE_TYPESCRIPT
```

```bash
# Integration tests collect .tsx files and parse without errors
cargo nextest run -p integration-tests --run-ignored=all
# → .tsx files included, zero new ParseError diagnostics
```

All 21 existing parser patterns work identically for both `.ts` and `.tsx` inputs. JSX expressions
in `.tsx` files are parsed without errors but do not produce additional import/export records (JSX is
not an import mechanism).

---

## Architecture

### Grammar selection (`crates/parser/src/typescript.rs`)

`parse_typescript` gains a `is_tsx: bool` parameter. When true, it loads `LANGUAGE_TSX`; when false,
`LANGUAGE_TYPESCRIPT`. Both grammars produce identical AST node kinds for imports, exports, dynamic
imports, and test cases — so all extraction functions remain unchanged.

```rust
pub fn parse_typescript(
    source: &str,
    file_id: FileId,
    is_tsx: bool,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    let mut parser = tree_sitter::Parser::new();
    let language = if is_tsx {
        &tree_sitter_typescript::LANGUAGE_TSX
    } else {
        &tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    parser.set_language(&(*language).into())
        .expect("failed to load grammar");
    // ... rest unchanged
}
```

### Call-site updates

Every caller of `parse_typescript` must pass the new `is_tsx` argument. The extension check
(`path.extension() == "tsx"`) should happen at the call site, not inside the parser, because the
parser operates on source strings and does not know the file path.

Callers to update:
- `crates/graph/src/build.rs` — graph builder, has access to file paths
- `crates/parser/tests/*.rs` — unit tests, pass `false` for existing tests
- `crates/integration-tests/` — integration test harness

### File collection (`crates/integration-tests/src/suite.rs`)

`collect_ts_files` is updated to also collect `.tsx` files (still excluding `.d.ts`):

```rust
if (ext == "ts" || ext == "tsx") && !path.to_string_lossy().ends_with(".d.ts") {
    files.push(path);
}
```

---

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/parser/src/typescript.rs` | update | Add `is_tsx` parameter, select grammar accordingly |
| `crates/parser/tests/import_tests.rs` | update | Pass `is_tsx: false` to all existing calls |
| `crates/parser/tests/export_tests.rs` | update | Pass `is_tsx: false` to all existing calls |
| `crates/parser/tests/dynamic_import_tests.rs` | update | Pass `is_tsx: false` to all existing calls |
| `crates/parser/tests/test_case_tests.rs` | update | Pass `is_tsx: false` to all existing calls |
| `crates/parser/tests/tsx_tests.rs` | create | TSX-specific tests: JSX in exports, JSX component files with imports |
| `crates/graph/src/build.rs` | update | Derive `is_tsx` from file extension at the call site |
| `crates/integration-tests/src/suite.rs` | update | Collect `.tsx` files, pass `is_tsx` flag |

---

## Task breakdown

### TSX-001 — Add `is_tsx` parameter to `parse_typescript`

**Deliverable:** Updated `parse_typescript` signature with grammar selection logic.

**Test filter:** `tsx_grammar`
**Context files:** `crates/parser/src/typescript.rs`, this brief

**Smart criteria:**
- `parse_typescript` accepts `is_tsx: bool` as third parameter
- When `is_tsx` is true, uses `LANGUAGE_TSX`; when false, uses `LANGUAGE_TYPESCRIPT`
- Existing behaviour for `.ts` files is unchanged (all existing parser tests still pass)

---

### TSX-002 — Update existing parser test call sites

**Deliverable:** All existing parser tests pass `is_tsx: false`.

**Test filter:** `import_|export_|dynamic_import_|test_case_`
**Context files:** `crates/parser/tests/import_tests.rs`, `crates/parser/tests/export_tests.rs`, `crates/parser/tests/dynamic_import_tests.rs`, `crates/parser/tests/test_case_tests.rs`

**Smart criteria:**
- Every call to `parse_typescript` in test files passes `false` as `is_tsx`
- All existing tests pass without modification to assertions
- No test is removed or renamed

---

### TSX-003 — Add TSX-specific parser tests

**Deliverable:** `crates/parser/tests/tsx_tests.rs` with tests for TSX-specific scenarios.

**Test filter:** `tsx_`
**Context files:** `crates/parser/src/typescript.rs`, `crates/parser/tests/import_tests.rs`

**Smart criteria:**
- Test that a `.tsx` source with JSX (`<div>`, `<Component />`) parses with zero diagnostics when `is_tsx: true`
- Test that the same source produces parse errors when `is_tsx: false`
- Test that imports/exports in a JSX-containing file are extracted correctly
- Test that a TSX file with a default-exported component (`export default function App() { return <div/> }`) extracts the default export

---

### TSX-004 — Update graph builder call site

**Deliverable:** `crates/graph/src/build.rs` derives `is_tsx` from file extension and passes it.

**Test filter:** `graph_build`
**Context files:** `crates/graph/src/build.rs`, `crates/parser/src/typescript.rs`

**Smart criteria:**
- `is_tsx` is determined by checking if the file path ends with `.tsx`
- The check is a simple extension comparison, not a regex or glob
- All existing graph tests pass

---

### TSX-005 — Update integration test file collection

**Deliverable:** `collect_ts_files` collects both `.ts` and `.tsx` files, passing the correct `is_tsx` flag.

**Test filter:** `effect_ts`, `trpc`
**Context files:** `crates/integration-tests/src/suite.rs`, `crates/parser/src/typescript.rs`

**Smart criteria:**
- `.tsx` files are included in the collected file set
- `.d.ts` files remain excluded
- The `is_tsx` flag is correctly derived from file extension when calling `parse_typescript`
- OSS integration tests pass with `.tsx` files included (zero new ParseError diagnostics)

---

## Verification

```bash
# 1. All existing tests pass (no regressions)
cargo xtask verify

# 2. New TSX tests pass
cargo xtask verify --filter tsx_

# 3. Integration tests include .tsx files
cargo nextest run -p integration-tests --run-ignored=all -E 'test(trpc)'
# → .tsx files parsed, no new ParseError diagnostics
```

---

## Out of scope

- Extracting JSX component references as dependencies (JSX is not an import mechanism)
- React-specific import inference (`import React from 'react'` auto-injection)
- `.jsx` file support (JavaScript, not TypeScript — different grammar entirely)
- Changing the public API of `ParsedFile` or adding JSX-specific record types
