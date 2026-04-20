# Spike 9 Findings: Dynamic Import Handling in Soll

## Hypothesis

Soll's import graph already follows dynamic `import()` expressions.

## Result: PARTIALLY CONFIRMED — collector exists, integration gap

### Collector: works correctly

Soll has a `ReactLazyCollector` (in `crates/facts/src/custom/react_lazy.rs`) that:
- Detects bare `import('./module')` expressions
- Detects `React.lazy(() => import('./Component'))` patterns
- Detects `await import('./module')` in all statement/expression contexts
- Ignores non-literal specifiers (`import(dynamicVar)`)
- Unit tests pass for all patterns

The collector is part of the `dynamic-imports` plugin, enabled by default.

### Integration: edges NOT appearing in `soll inspect`

When running `soll inspect` on a file containing only dynamic imports:
```typescript
const a = import("../index.js");
const b = await import("../../native/index.js");
export const dummy = { a, b };
```

Result: **zero edges**. The fact collectors ran (ReactLazy listed in timing output at 0ms) but produced no import edges. A fresh file (cache miss confirmed) still produced zero edges.

Contrast with unit tests: the collector correctly returns `ImportAction::Add` for the same patterns. The gap is between the collector producing `import_actions` and those actions being applied to the graph in the `inspect` command path.

### Root cause hypothesis

The `inspect` command may be using a different code path than the full graph build that doesn't apply `import_actions` from fact collectors. The fact collector integration in `crates/facts/src/extract.rs` (lines 307-322) does handle `ImportAction::Add`, but the `inspect` path may skip this step or not merge collector outputs into the final edge set.

This is an **existing bug**, not an architectural gap. The collector and the integration code exist — they're just not wired correctly in the `inspect` path.

## Impact Assessment

**For the Playwright test selection brief**: LOW impact.

1. Dynamic `import()` in server-side code is uncommon. Most server imports are static.
2. Client-side code splitting via `React.lazy`/`dynamic()` is tracked by the sourcemap manifest (the bundler includes all sources in the chunk's sourcemap regardless of how they were imported).
3. The only untracked case would be: a Server Component that uses `await import('./server-util')` where `server-util` is server-only and doesn't appear in any client sourcemap. This is rare.
4. Once the integration bug is fixed, dynamic imports will be covered automatically.

## Recommendation

- File a bug for the `inspect` command not applying `import_actions` from fact collectors
- Do NOT block the Playwright brief on this — the coverage gap is narrow
- The fix is likely a small integration change, not an architectural redesign
