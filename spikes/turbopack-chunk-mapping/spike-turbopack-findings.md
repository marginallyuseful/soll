# Spike Findings: Turbopack Chunk-to-Source Mapping

## Status: H1 confirmed (sourcemap scanning — prod and dev). H2 rejected.

## Method

Created a minimal Next.js 15.5 App Router app with: Server Component page (`page.tsx`), client component (`ItemCard.tsx`), shared utility (`format.ts`), server-only data module (`data.ts`), layout (`layout.tsx`), and API route (`route.ts`). Built with `next build --turbopack` and `productionBrowserSourceMaps: true`. Examined all `.map` files, tested `TURBOPACK_STATS=1`, and inspected dev-mode serving.

## EXP-01: Turbopack Sourcemap Format

### Protocol prefixes

Turbopack sourcemaps use three distinct prefixes in the `sources[]` array:

| Prefix | Content | Action |
|---|---|---|
| `turbopack:///[project]/` | User and project files (including node_modules) | Keep — strip prefix, filter node_modules |
| `turbopack:///[next]/` | Next.js internal framework code | Discard |
| `turbopack:///[turbopack]/` | Turbopack runtime code | Discard |

### `[project]` root resolution

`[project]` maps to the upstream git repository root, not the Next.js project directory. In our worktree test setup:

- `[project]` = `/Users/mario.nebl/Development/personal/soll/` (main repo root)
- Next.js project = `.../.claude/worktrees/giggly-weaving-scott/spikes/turbopack-chunk-mapping/test-app/`
- After stripping prefix: `.claude/worktrees/giggly-weaving-scott/spikes/turbopack-chunk-mapping/test-app/src/lib/format.ts`

**In a standard project** (not a worktree nested several levels deep), `[project]` would be the git root and paths after stripping would be directly git-root-relative. The normalization algorithm is: strip `turbopack:///[project]/`, then compute the relative path from the git root.

### Sourcemap structure

| Property | Value |
|---|---|
| `version` | 3 |
| `sourceRoot` | undefined (absent) |
| Format | Standard (single `sources[]` + `mappings`) for chunks |
| Index format | Used for `page.js.map` / `route.js.map` entry points, but these have 0 sections — actual code lives in referenced chunks |
| `sourcesContent` | Present in some chunks, absent in others |
| `ignoreList` | Present in some chunks |

### Virtual module entries

Client components imported from Server Components produce a proxy entry:
```
turbopack:///[project]/.../src/components/ItemCard.tsx/__nextjs-internal-proxy.mjs
```
This is a virtual module created by Next.js for the RSC boundary. The real file path is obtained by stripping the `/__nextjs-internal-proxy.mjs` suffix.

### Query-string modules

Some entries are just query strings (e.g., `?5cc3`). These are anonymous/virtual modules and should be discarded.

## EXP-02: Sourcemap → ChunkEntry Conversion

**Result: 6/6 source files covered. Full success.**

### Key finding: follow `sourceMappingURL`, don't assume `.js.map`

Turbopack uses **split naming** for client-side chunks:
- `.js` file has a content hash for browser caching (e.g., `550c83a2c77e6586.js`)
- `sourceMappingURL` inside the JS references a `.map` file with a **different** hash (e.g., `5371d7a05651a68c.js.map`)

The scanner must parse the `//# sourceMappingURL=` comment from the JS file to find the correct `.map` file, rather than assuming `<name>.js` → `<name>.js.map`. Server-side chunks use conventional matching.

### Coverage matrix

| Source file | Client chunk | Server chunk (RSC) | Server chunk (SSR) |
|---|---|---|---|
| `src/components/ItemCard.tsx` | `static/chunks/550c83a2c77e6586.js` | — | `ssr/[root-of-the-server]__94bf38ce._.js`, `ssr/d95fd_..._ItemCard_tsx_67b85ed9._.js` |
| `src/lib/format.ts` | `static/chunks/550c83a2c77e6586.js` | `chunks/[root-of-the-server]__31436d3f._.js` | `ssr/[root-of-the-server]__94bf38ce._.js`, `ssr/d95fd_..._ItemCard_tsx_67b85ed9._.js` |
| `src/lib/data.ts` | — | `chunks/[root-of-the-server]__31436d3f._.js` | `ssr/[root-of-the-server]__94bf38ce._.js` |
| `src/app/page.tsx` | — | — | `ssr/[root-of-the-server]__94bf38ce._.js` |
| `src/app/layout.tsx` | — | — | `ssr/d95fd_..._layout_tsx_352d77e4._.js` |
| `src/app/api/items/route.ts` | — | `chunks/[root-of-the-server]__31436d3f._.js` | — |

**Observations:**
- Server Components (`page.tsx`) appear only in SSR chunks, not client chunks — consistent with Spike 3 findings that client sourcemaps miss server code
- Client components (`ItemCard.tsx`) appear in both client chunks (for browser) and SSR chunks (for server-side rendering)
- Shared utilities (`format.ts`) appear in multiple chunks across client and server
- The API route (`route.ts`) appears only in server chunks

### Processing time

Scanning 48 chunks with sourcemaps, parsing JSON, extracting and normalizing sources: **< 100ms** for this small app. Expected to stay well under 1s for production apps.

## EXP-03: Dev Mode Sourcemap Availability

**Result: No `.map` files on disk. Sourcemaps are inline (eval-source-map), served via HTTP only.**

### Key findings

1. **Zero `.map` files on disk** in `.next/` during dev mode
2. **`page.js.map` returns 404** when requested via HTTP
3. **Inline sourcemaps** embedded inside `eval()` blocks as `data:application/json;base64,...`
4. **`sourceURL` comments** present inside eval blocks, using `webpack-internal:///` protocol:
   ```
   sourceURL=webpack-internal:///(app-pages-browser)/./src/components/ItemCard.tsx
   sourceURL=webpack-internal:///(app-pages-browser)/./src/lib/format.ts
   ```

### Dev mode path format

After stripping `webpack-internal:///(app-pages-browser)/`:
- Paths are `./`-prefixed and relative to the Next.js project root
- e.g., `./src/components/ItemCard.tsx` → `src/components/ItemCard.tsx`

### Implications for Playwright adapter

For dev mode (the primary Playwright use case), three options exist:

1. **Build-then-test**: Run `next build --turbopack` before E2E tests, use production sourcemaps → works with the scanner as-is
2. **Parse eval-source-map chunks**: Fetch chunks via HTTP, extract base64 inline sourcemaps from eval blocks, parse per-module sourcemaps → complex, fragile
3. **Extract `sourceURL` from chunks**: Simpler variant — just extract `sourceURL=` comments from eval blocks to get the file list per chunk → loses sourcemap offset data but sufficient for chunk→file mapping

**Recommendation:** ~~Option 1 (build-then-test) for production CI. Option 3 as a lightweight dev-mode fallback. Option 2 is not worth the complexity.~~

### Update: dev mode on-disk JS with inline sourcemaps (EXP-03b)

Further investigation revealed that **dev mode JS files ARE written to disk** in `.next/server/app/` and `.next/static/chunks/app/`. These files use the `eval-source-map` devtool — each module's code is wrapped in `eval()` with an inline base64 sourcemap appended.

**Extracting inline sourcemaps from on-disk dev files works:**

| File on disk | User sources found |
|---|---|
| `.next/server/app/page.js` | `page.tsx`, `layout.tsx`, `data.ts`, `format.ts`, `ItemCard.tsx` (5/6) |
| `.next/server/app/api/items/route.js` | `route.ts`, `data.ts`, `format.ts` (3/6) |
| `.next/static/chunks/app/page.js` | `ItemCard.tsx`, `format.ts` (2/6) |
| **Union** | **6/6** |

**Path format in dev inline sourcemaps:** Absolute filesystem paths (e.g., `/Users/.../src/lib/format.ts`). Simpler to normalize than production's protocol-prefixed paths — just `path.relative(gitRoot, source)`.

**Critical observation:** The dev server writes these files **after compilation** (triggered by the first request to a route). The scanner must wait until the dev server has compiled the requested pages. In the Playwright workflow, this happens naturally: the test navigates to a page → dev server compiles → JS written to disk → scanner reads it.

**Revised approach:** A single scanner that handles both modes:
1. **Production:** Parse `.map` files, strip `turbopack:///[project]/` prefix
2. **Dev:** Parse inline base64 sourcemaps from on-disk JS files in `.next/`, paths are already absolute

No build-before-test requirement. No HTTP fetching. The same `ChunkEntry[]` contract for both modes.

## EXP-04: TURBOPACK_STATS Output

**Result: Stats file exists but is incomplete. Rejected as primary approach.**

### Format

`TURBOPACK_STATS=1 next build --turbopack` produces webpack-compatible stats files:
- `.next/server/webpack-stats.json` (top-level)
- `.next/server/app/page/webpack-stats.json` (per-page)
- `.next/server/app/api/items/route/webpack-stats.json` (per-route)

Top-level structure:
```json
{
  "version": "...",
  "entrypoints": {...},
  "assets": [...],  // 5 assets
  "chunks": [...],  // 5 chunks (client only)
  "modules": [...]  // 168 modules
}
```

### Critical deficiencies

1. **Only 1 of 6 user source files** listed in modules (`ItemCard.tsx` only — missing `format.ts`, `data.ts`, `page.tsx`, `layout.tsx`, `route.ts`)
2. **Client chunks only** — no server-side chunks in the stats
3. **API route stats show 0 user modules** despite the route importing `data.ts` and `format.ts`
4. **Module→chunk mapping incomplete** — even the listed module correctly points to its chunk, but most modules are missing entirely

**Verdict:** `TURBOPACK_STATS` is designed for bundle analysis tools (Statoscope), not for complete module→chunk mapping. The sourcemap approach provides complete coverage where stats does not.

## EXP-05: Dev vs Production Path Format Comparison

| Aspect | Production build | Dev mode (on-disk JS) | Dev mode (HTTP-served JS) |
|---|---|---|---|
| Sourcemap location | External `.map` files on disk | Inline base64 in eval blocks (on disk) | Inline base64 in eval blocks (served) |
| Protocol prefix in `sources[]` | `turbopack:///[project]/` | None (absolute filesystem paths) | N/A (same as on-disk) |
| `sourceURL` in eval blocks | N/A | `webpack-internal:///(scope)/./src/...` | Same |
| Path format | Relative to `[project]` root | Absolute filesystem paths | Absolute filesystem paths |
| Example source | `turbopack:///[project]/.../src/lib/format.ts` | `/Users/.../test-app/src/lib/format.ts` | Same |
| After normalization | git-root-relative | git-root-relative via `path.relative(gitRoot, src)` | Same |

**Two normalization strategies needed, both simple:**
- **Production:** Strip `turbopack:///[project]/`, compute path relative to git root
- **Dev:** Paths are already absolute — just `path.relative(gitRoot, source)`

Both converge on the same git-root-relative path. The Vite plugin's `toGitRelative()` function works for production; `path.relative()` works for dev.

## Conclusions

### H1: Post-build sourcemap scanning — CONFIRMED (both prod and dev)

The sourcemap scanning approach works for Turbopack in **both production and dev mode**:

**Production builds:**
- **6/6 user source files** found across client and server chunks
- All chunk types covered (client, server RSC, server SSR)
- Processing time negligible (< 100ms)
- Well-defined protocol prefix (`turbopack:///[project]/`) with straightforward stripping
- Virtual module entries (`__nextjs-internal-proxy.mjs`) easily normalized
- `sourceMappingURL` following required for client chunks (split naming)

**Dev mode:**
- **6/6 user source files** found from on-disk JS files in `.next/`
- Server JS (`.next/server/app/*.js`) and client JS (`.next/static/chunks/app/*.js`) both written to disk after compilation
- Inline base64 sourcemaps extractable from eval blocks
- Paths are absolute filesystem paths — simplest normalization (`path.relative(gitRoot, src)`)
- **No build-before-test required. No HTTP fetching needed.**

### H2: TURBOPACK_STATS — REJECTED

Stats output is too incomplete (1/6 user modules, client-only chunks). Not viable as a data source.

### Dev mode DX: no regression

The dev server writes JS files with inline sourcemaps to `.next/` on disk after compilation. The scanner reads these — same `ChunkEntry[]` contract as production, no extra build step.

**Timing in the Playwright workflow:**
1. Test navigates to page → dev server compiles → JS written to `.next/`
2. Fixture runs scanner on `.next/` → builds chunk overlay
3. Test proceeds with chunk→source mapping available

This is analogous to Vite's `writeBundle` hook — the mapping is available after compilation, before the test needs it. Turbopack compiles lazily (per-route), but since Playwright triggers compilation by navigating, files are guaranteed on disk when the scanner runs. Routes not yet navigated to produce no chunks — correct behavior, since unvisited routes aren't relevant to the current test.

### Implementation recommendation

**Single unified sourcemap scanner** that handles both modes:

```
scanChunkOverlay(buildDir: string): ChunkEntry[]
  1. Find JS files in buildDir
  2. For each JS file:
     a. Check for external .map file (prod mode):
        - Follow sourceMappingURL comment → read .map file
        - Parse sources[], strip turbopack:///[project]/ prefix
     b. If no .map file, check for inline sourcemaps (dev mode):
        - Extract base64 blocks from eval() calls
        - Decode, parse sources[] (absolute paths)
  3. Filter: keep [project] sources, discard [next]/[turbopack]/node_modules
  4. Normalize paths to git-root-relative
  5. Return ChunkEntry[]
```

Normalization rules:

| Mode | Source format | Normalization |
|---|---|---|
| Turbopack prod | `turbopack:///[project]/path` | Strip prefix, resolve relative to git root |
| Turbopack dev | `/absolute/path/to/src/file.ts` | `path.relative(gitRoot, source)` |
| Webpack (Next.js) | `webpack://_N_E/./path` | Strip prefix + `./`, project-relative |
| Vite prod | Absolute paths | `path.relative(gitRoot, source)` |
| Vite dev | URL = file path | URL heuristic |

The scanner is ~150 LOC (proven by `scan-chunks.mjs` PoC). It can **replace the Vite-specific plugin** (`@marginallyuseful/soll-vite`) since it produces the same `ChunkEntry[]` without requiring bundler-specific hooks.

### Open questions for implementation

1. **`[project]` root detection**: In the worktree test, `[project]` mapped to the upstream soll repo root (found via `.git` directory traversal). In a standard Next.js project, it likely maps to the directory with the lockfile or `.git`. Need to verify with a standalone Next.js project (not nested in a worktree).

2. **`productionBrowserSourceMaps` requirement (prod only)**: Dev mode sourcemaps are always present. Production builds require `productionBrowserSourceMaps: true` for client-side `.map` files. Server-side chunks always have sourcemaps regardless. Should we enforce this in a config wrapper, or just document it?

3. **Dev mode lazy compilation timing**: The scanner must run AFTER the dev server has compiled the route. In the Playwright fixture workflow, this happens naturally. For standalone CLI usage, the user would need to ensure the dev server has compiled the relevant pages first.

4. **Server-side chunk deduplication**: The same source file (`format.ts`) appears in multiple server chunks (RSC + SSR). The `ChunkEntry[]` correctly represents this (one entry per chunk), but downstream consumers should handle duplicate source files across entries.
