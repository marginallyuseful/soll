# soll landing site

Next.js documentation site for soll, powered by [Fumadocs](https://fumadocs.vercel.app/).

## Development

```bash
bun run dev        # Start dev server on localhost:3000
bun run build      # Production build
bun run typecheck  # Type-check without emit
bun run test       # Unit tests (bun:test)
```

## E2E tests (Playwright + soll test selection)

The landing site uses Playwright for browser tests with soll-based test selection.
When soll has recorded which chunks each test loads, subsequent runs skip tests
that aren't affected by the current change.

### First-time setup

```bash
bunx playwright install chromium   # Install browser
```

### Running tests

```bash
# Full run (no test selection, no production build needed):
cd sites/landing && bunx playwright test

# With soll test selection (requires production build + turbopack scan):
bun run test:e2e:setup   # next build && soll-turbopack .next
bun run test:e2e         # playwright test (fixture skips unaffected tests)
```

### How test selection works

1. `next build` produces production bundles with sourcemaps (enabled via `productionBrowserSourceMaps`)
2. `soll-turbopack .next` scans sourcemaps and writes chunk-to-source mappings to the soll plugin store
3. During test execution, the `@marginallyuseful/soll-playwright` fixture:
   - Checks if the test is affected by the current git diff via soll's import graph
   - If not affected, skips the test with an annotation
   - If affected (or on first run with no recorded edges), runs the test and records which network URLs it loaded
   - Maps URLs back to chunks and persists test-to-chunk edges for future runs

### CI

The `e2e-landing` job in CI handles all of the above automatically. It only runs
when soll detects changes affecting `sites/landing/`, `packages/playwright/`,
`packages/turbopack/`, or `crates/napi/`.
