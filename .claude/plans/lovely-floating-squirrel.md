# Plan: Parser Pattern Integration Tests + Reference Doc

## Context

The parser crate has 27 import tests, 15 export tests, and 7 test-case tests — all against synthetic snippets. We want equivalent integration tests that parse **real files from OSS repos** to validate the same patterns hold in the wild. This catches parser regressions that synthetic tests miss (e.g., unusual formatting, comment placement, edge-case syntax).

All 21 patterns can be sourced from just 2 repos: **trpc** (20 patterns) and **turborepo** (1 pattern: side-effect import).

## Deliverables

1. **`crates/integration-tests/src/parse_helper.rs`** — shared helper to parse a single file from a `RepoFixture`
2. **`crates/integration-tests/tests/parser_patterns.rs`** — 21 `#[ignore]` tests grouped by category
3. **`docs/briefs/05-parser-pattern-mapping.md`** — reference doc mapping unit test patterns → OSS files

## File Changes

### New: `crates/integration-tests/src/parse_helper.rs`

`FixtureParse` struct + `parse_fixture_file(fixture, rel_path)` function.
- Reads file from `fixture.root.join(rel_path)`
- Panics with hint if file missing (signals stale pinned commit)
- Returns `FixtureParse { parsed: ParsedFile, interner: Interner, diagnostics: DiagnosticBag }`

### Edit: `crates/integration-tests/src/lib.rs`

Add `pub mod parse_helper;`

### New: `crates/integration-tests/tests/parser_patterns.rs`

21 tests in 3 `mod` blocks: `imports` (10), `exports` (8), `test_cases` (3).

All tests `#[ignore]`, prefix `pattern_`, structural assertions (not exact values).

Run with:
```bash
cargo nextest run -p integration-tests --run-ignored=all -E 'test(pattern_)'
```

### Pattern → File Mapping

| # | Pattern | Repo | File (relative to repo root) |
|---|---------|------|------------------------------|
| 1 | Named import single | trpc | `www/og-image/utils/zodParams.ts` |
| 2 | Named import multiple | trpc | `www/scripts/check-twoslash.ts` |
| 3 | Named import with alias | trpc | `packages/tests/server/validators.test.ts` |
| 4 | Default import | trpc | `www/docusaurus.config.ts` |
| 5 | Namespace import | trpc | `examples/openapi-codegen/src/scripts/codegen.ts` |
| 6 | Combined default + named | trpc | `examples/next-sse-chat/src/server/routers/channel.ts` |
| 7 | Side-effect import | turborepo | `examples/with-typeorm/packages/typeorm-service/src/orm-config.ts` |
| 8 | Dynamic import (literal) | trpc | `packages/next/src/ssrPrepass.ts` |
| 9 | Type-only named import | trpc | `www/docusaurus.config.ts` |
| 10 | Type-only default import | trpc | `packages/server/src/adapters/ws.ts` |
| 11 | Named export list | trpc | `www/src/utils/handleSmoothScrollToSection.ts` |
| 12 | Named export with alias | trpc | `examples/.experimental/next-app-dir/src/app/api/trpc/[trpc]/route.ts` |
| 13 | Inline export | trpc | `www/og-image/utils/zodParams.ts` |
| 14 | Default export | trpc | `www/docusaurus.config.ts` |
| 15 | Wildcard re-export | trpc | `packages/next/src/index.ts` |
| 16 | Barrel file (3+ wildcards) | trpc | `packages/react-query/src/shared/polymorphism/index.ts` |
| 17 | Named re-export | trpc | `packages/react-query/src/server/index.ts` |
| 18 | Named re-export with alias | trpc | `packages/server/src/adapters/next-app-dir.ts` |
| 19 | describe block | trpc | `packages/react-query/test/createQueryUtils.test.ts` |
| 20 | it/test block | trpc | `packages/react-query/test/createQueryUtils.test.ts` |
| 21 | Nested describe+it+symbols | trpc | `packages/react-query/test/createQueryUtils.test.ts` |

### Assertion Strategy

**Structural, not exact values.** Each test asserts that a parsed property _exists_ rather than matching exact strings. Examples:

- Pattern 1: "at least one import with `names.len() == 1`, no default, no namespace, not type-only"
- Pattern 10: "at least one import with `is_type_only && default.is_some()`"
- Pattern 16: "at least 3 exports matching `ExportKind::ReExportWildcard`"
- Pattern 21: "describe exists, it/test exists, at least one it/test has `symbols_used.len() >= 1`"

This makes tests resilient to upstream refactors — only a file deletion breaks them.

### New: `docs/briefs/05-parser-pattern-mapping.md`

Reference document with:
- Full mapping table (21 patterns × 6 repos) showing which patterns each repo covers
- Coverage gaps per repo
- Recommended files for each pattern
- Guidance for updating when pinned commits change

## Verification

```bash
# 1. Run just the new pattern tests
cargo nextest run -p integration-tests --run-ignored=all -E 'test(pattern_)'

# 2. Run full integration suite to ensure no regressions
cargo nextest run -p integration-tests --run-ignored=all

# 3. Run cargo xtask verify for fmt/clippy/unit tests
cargo xtask verify
```

## Implementation Order

1. Create `parse_helper.rs` + update `lib.rs`
2. Create `parser_patterns.rs` with all 21 tests
3. Create `docs/briefs/05-parser-pattern-mapping.md`
4. Run verification
