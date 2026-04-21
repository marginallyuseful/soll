# Spike: Miniflare sourcemaps and dispatchFetch interception

## Spike A: Wrangler build sourcemap output

### Method

Minimal Cloudflare Worker using itty-router with 3 routes across 4 source files:
- `src/index.ts` -- entry, router setup
- `src/routes/users.ts` -- GET /api/users
- `src/routes/orders.ts` -- GET /api/orders
- `src/lib/db.ts` -- shared utility imported by both handlers

Built with: `npx wrangler deploy --dry-run --outdir dist`

### Findings

1. **Sourcemaps are produced by default.** No additional esbuild configuration needed. Running `wrangler deploy --dry-run --outdir dist` produces `index.js` and `index.js.map`.

2. **Standard v3 sourcemap with full source paths.** The `sources` array contains relative paths to all original source files:
   ```json
   [
     "../node_modules/itty-router/index.mjs",
     "../src/lib/db.ts",
     "../src/routes/users.ts",
     "../src/routes/orders.ts",
     "../src/index.ts"
   ]
   ```

3. **`sourcesContent` is included and complete.** All 5 sources have their full content embedded in the sourcemap (5/5 non-null). This means the sourcemap is self-contained -- we don't need to read source files separately.

4. **`sourceRoot` is set to `"dist"`.** Source paths are relative to the dist directory (`../src/...`), which resolves correctly to the project's `src/` directory.

5. **App sources vs vendor sources are easily distinguished.** Vendor sources contain `node_modules/` in their path; app sources don't. Simple string filter is sufficient.

6. **All 4 expected source files are present.** The sourcemap correctly maps all original TypeScript files that contribute code to the bundle:
   - `src/index.ts`
   - `src/lib/db.ts`
   - `src/routes/users.ts`
   - `src/routes/orders.ts`

7. **`wrangler build` exists** but is equivalent to a dry-run and doesn't accept `--outdir`. Use `wrangler deploy --dry-run --outdir` for persisted output.

### Implications for soll

- Given a wrangler project, soll can run `wrangler deploy --dry-run --outdir <tmpdir>`, parse the sourcemap, and extract the list of source files that contribute to the bundle.
- The bundle is a single file (esbuild output), so the sourcemap's `sources[]` array is the complete transitive closure of imports from the entry point.
- Filtering out `node_modules` paths gives exactly the set of project source files.
- This is **static analysis on build artifacts** -- no runtime instrumentation needed for the "which source files are in the bundle" question.

## Spike B: dispatchFetch interception

### Method

Three approaches tested to intercept `Miniflare.dispatchFetch()` calls:

| # | Approach | Technique |
|---|----------|-----------|
| 1 | Monkey-patch prototype | `Miniflare.prototype.dispatchFetch = wrapped` |
| 2 | Instance wrapper | `mf.dispatchFetch = wrappedOriginal.bind(mf)` |
| 3 | Proxy | `new Proxy(mf, { get trap for dispatchFetch })` |

Each approach was tested with 3 routes (/api/users, /api/orders, /api/health).

### Results

| Approach | Intercepts? | URL correct? | Worker OK? | Test file tracked? |
|----------|-------------|-------------|------------|-------------------|
| 1. Prototype patch | **NO** | N/A | YES | N/A |
| 2. Instance wrapper | **YES** | YES | YES | YES |
| 3. Proxy | **YES** | YES | YES | YES |

### Detailed findings

**Approach 1 -- Prototype monkey-patch: FAILS**

`dispatchFetch` is defined as an **own property** on each Miniflare instance (verified via `Object.hasOwn(mf, "dispatchFetch") === true`). JavaScript's property lookup order means own properties shadow prototype properties, so patching the prototype has no effect on existing instances.

Even patching before construction doesn't help: the constructor sets `dispatchFetch` as an own property, overwriting any prototype value.

**Approach 2 -- Instance wrapper: WORKS**

Replacing `mf.dispatchFetch` directly on the instance with a wrapped version works perfectly:
- The URL is available as the first argument (always a string in Miniflare's API)
- The original function continues to work correctly when called via `.bind(mf)` or `.call(this, ...)`
- `import.meta.filename` can be captured at interception time to track which test file made the call
- 3/3 calls recorded with correct URLs

This is the simplest working approach.

**Approach 3 -- Proxy: WORKS**

Wrapping the Miniflare instance in a Proxy with a `get` trap for `dispatchFetch` works perfectly:
- Same interception quality as approach 2
- Slightly more overhead due to Proxy trap invocation on every property access
- Methods other than `dispatchFetch` need `.bind(target)` to maintain correct `this` context
- 3/3 calls recorded with correct URLs

More complex than approach 2 but could intercept multiple methods without modifying the instance.

### Recommendation

**Use Approach 2 (instance wrapper)** for soll's Miniflare integration:

1. Simplest implementation -- one function that wraps `mf.dispatchFetch`
2. No Proxy overhead on unrelated property accesses
3. Works reliably because it directly replaces the own property
4. Can be wrapped in a helper: `const mf = instrument(new Miniflare({...}))`

The interception point gives us:
- **URL** of the dispatched request (first arg to `dispatchFetch`)
- **Test file** identity (via `import.meta.filename` or caller tracking)
- **Timestamp** for ordering

### Implications for soll

The combination of both spikes enables a complete test selection strategy for Miniflare:

1. **Static phase (Spike A):** Parse wrangler build sourcemaps to know which source files are in the bundle. This gives the "bundled output -> source files" mapping.

2. **Runtime phase (Spike B):** Instrument `dispatchFetch` via instance wrapping to record which URLs each test sends. This gives the "test -> URL" mapping.

3. **Combined:** If soll knows which route handler maps to which source files (via sourcemap line mappings or static route analysis), and which tests call which URLs, it can determine: "test X calls URL /api/users, which is handled by src/routes/users.ts, which imports src/lib/db.ts -- so if db.ts changes, test X is affected."

The missing piece is **URL -> handler file mapping**, which requires either:
- Static route analysis (parse the router setup to map URL patterns to handler imports)
- Sourcemap line-level mapping (map the handler function's location in the bundle back to its source file)
- Or conservatively: any change to any file in the sourcemap invalidates all tests for that worker
