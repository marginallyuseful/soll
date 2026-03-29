# Parser Pattern Mapping

Reference document mapping the 21 unit-test parser patterns to real OSS files used in integration tests.

## Pattern → File Mapping

| # | Pattern | Repo | File (relative to repo root) |
|---|---------|------|------------------------------|
| 1 | Named import (single) | trpc | `www/og-image/utils/zodParams.ts` |
| 2 | Named import (multiple) | trpc | `www/scripts/check-twoslash.ts` |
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

## Coverage by Repo

| Repo | Patterns Covered | Gap |
|------|-----------------|-----|
| trpc | 1-6, 8-21 (20/21) | Side-effect import |
| turborepo | 7 (1/21) | All except side-effect import |

## Updating When Pinned Commits Change

When a repo's pinned commit is updated in `crates/integration-tests/src/repos.rs`:

1. Run the pattern tests: `cargo nextest run -p integration-tests --run-ignored=all -E 'test(pattern_)'`
2. If a test fails with "failed to read", the file was moved or deleted upstream
3. Search the repo for an alternative file exhibiting the same pattern
4. Update both the test file path in `parser_patterns.rs` and this mapping table
