# Spike: Vitest Pool Workers — soll import graph tracing

## Objective

Verify that soll's import graph correctly traces the `@cloudflare/vitest-pool-workers` direct-import pattern, where tests import the worker module directly:

```typescript
import worker from "../src/index";
```

## Setup

Minimal Cloudflare Worker project under `spikes/vitest-pool-workers/`:

```
src/index.ts           — worker entry point (fetch handler), imports routes/orders
src/routes/orders.ts   — route handler, imports lib/db
src/lib/db.ts          — shared database utility
test/worker.test.ts    — direct import: import worker from "../src/index"
test/integration.test.ts — virtual module: import { exports } from "cloudflare:workers"
```

No runtime dependencies installed. Files contain valid TypeScript syntax only.

## Results

### Pattern 1: Direct import (`import worker from "../src/index"`)

**soll fully resolves the transitive dependency graph.**

```
worker.test.ts
  -> src/index.ts          (Resolved)
     -> src/routes/orders.ts  (Resolved)
        -> src/lib/db.ts      (Resolved)
```

All three worker source files appear in the `nodes` array. The `ExtensionProbe` specifier reducer successfully resolves extensionless imports like `../src/index` to `../src/index.ts`.

This means: if `src/lib/db.ts` changes, `soll affected --changed src/lib/db.ts` will include `test/worker.test.ts` in the affected set. Test scoping works correctly.

### Pattern 2: Virtual module (`import { exports } from "cloudflare:workers"`)

**soll correctly shows NO connection to worker source.**

The `cloudflare:workers` import is listed as `Unresolved` — it is a runtime-injected virtual module with no static file target. The test file's dependency graph contains zero worker source files.

This means: if `src/lib/db.ts` changes, `soll affected` will NOT include `integration.test.ts`. Tests using this pattern would be missed by affected-set scoping.

## Key findings

1. **Direct import pattern works out of the box.** No configuration changes or new resolvers needed. soll's `file-relative` resolution with `ExtensionProbe` handles `import worker from "../src/index"` correctly.

2. **Virtual module pattern (`cloudflare:workers`) is an opaque boundary.** This is expected — the import target is a runtime protocol, not a file path. soll cannot (and should not try to) resolve it.

3. **Recommendation for Cloudflare Workers projects:** Use the direct import pattern (`import worker from "../src/index"`) for tests that need to be included in affected-set analysis. The `cloudflare:workers` pattern is a gap that soll cannot bridge without a Cloudflare-specific resolver that reads `wrangler.toml` to map the virtual module to the worker entry point.

4. **Note on git index requirement:** Files must be committed (not just staged) for soll's file-relative resolution to work. During this spike, staged-only files had their imports marked as `Unresolved`. After committing, resolution succeeded. This is consistent with soll's design of reading from the git object database.

## Conclusion

soll handles the `@cloudflare/vitest-pool-workers` direct-import pattern correctly with zero configuration. The `cloudflare:workers` virtual module pattern is a known gap that would require a dedicated resolver (reading `wrangler.toml` main field) to bridge.
