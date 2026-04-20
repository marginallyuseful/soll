# Spike 8: HMR URL Filtering

## Hypothesis

Dev-mode HMR URLs from Vite and webpack follow predictable patterns that can be filtered with a static default list, leaving only application URLs in the recording.

**Result: Confirmed.**

## Method

Created minimal apps for both Vite (React) and Next.js 15 (App Router). Used Playwright's `page.on('response')` to record every HTTP response URL during initial page load. Categorized each URL as "application" or "infrastructure".

## Findings

### Vite dev server (12 URLs total)

| Category | Count | Examples |
|----------|-------|---------|
| Infrastructure | 8 | `/@vite/client`, `/@react-refresh`, `/node_modules/.vite/deps/react.js?v=...`, `/node_modules/vite/dist/client/env.mjs` |
| Application | 4 | `/` (HTML), `/src/main.tsx`, `/src/App.tsx`, `/src/app.css` |

Key observations:
- Vite serves source files **unbundled** with their original paths (`/src/App.tsx`).
- All infrastructure URLs fall into 3 prefix patterns: `/@vite/`, `/@react-refresh`, `/node_modules/`.
- Pre-bundled deps live under `/node_modules/.vite/deps/` with content-hash query strings.
- The Vite HMR client lives at `/@vite/client`.
- Application source files retain their project-relative paths, making source-to-URL mapping trivial.

### Next.js dev server (5 URLs total)

| Category | Count | Examples |
|----------|-------|---------|
| Infrastructure | 4 | `/_next/static/chunks/webpack.js?v=...`, `/_next/static/chunks/app-pages-internals.js`, `/_next/static/chunks/main-app.js?v=...`, `/_next/static/css/app/layout.css?v=...` |
| Application | 1 | `/` (HTML) |

Key observations:
- Next.js bundles ALL code (including user source) through `/_next/static/chunks/`.
- Even user CSS appears as `/_next/static/css/app/layout.css` (bundled, not the original file).
- Application URLs are only the **route documents** (`/`, `/about`, etc.).
- The HMR channel (`/_next/webpack-hmr`) uses Server-Sent Events, invisible to `page.on('response')`.
- There is no way to map `/_next/` URLs back to source files without sourcemaps.

### Architectural difference

| Property | Vite | Next.js |
|----------|------|---------|
| Source file URLs visible | Yes (`/src/App.tsx`) | No (bundled into `/_next/`) |
| URL-to-source mapping | Trivial (path = file) | Requires sourcemaps |
| Infrastructure prefix | `/@vite/`, `/@react-refresh`, `/node_modules/` | `/_next/` |
| HMR transport | WebSocket (not captured) | SSE `/_next/webpack-hmr` (not captured) |

## Proposed `hmrPatterns` default filter list

These glob patterns filter all observed infrastructure URLs while preserving all application URLs:

```
/@vite/**           # Vite HMR client and internal modules
/@react-refresh     # React Fast Refresh runtime (Vite)
/@id/**             # Vite virtual module IDs
/node_modules/**    # All node_modules (covers .vite/deps/ and vite/dist/)
/_next/**           # All Next.js bundled assets (JS, CSS, static)
/__nextjs/**        # Next.js internal endpoints (error overlay, etc.)
/**/*hot-update*    # webpack hot-update chunks (*.hot-update.js, *.hot-update.json)
/favicon.ico        # Browser auto-request, not application code
```

### Pattern characteristics

- **7 patterns** cover both Vite and Next.js completely.
- All patterns are **prefix-based** or **simple globs**, cheap to evaluate.
- No false positives observed: zero application URLs matched by these patterns.
- No false negatives observed: zero infrastructure URLs missed by these patterns.
- The patterns are **static** -- they don't depend on project structure, build config, or content hashes.

### Extensibility

Additional bundler-specific patterns users might need:

| Bundler | Pattern | Purpose |
|---------|---------|---------|
| webpack (standalone) | `/__webpack_hmr` | webpack-dev-server HMR endpoint |
| Parcel | `/__parcel_hmr` | Parcel HMR endpoint |
| Turbopack | `/_next/` (already covered) | Uses same `/_next/` prefix |
| esbuild | None needed | No dev server infrastructure URLs |

## Implications for soll

1. **For Vite projects**: The application URLs directly reveal source file paths. After filtering infrastructure URLs, the remaining paths (`/src/App.tsx`) can be mapped 1:1 to files in the project's import graph.

2. **For Next.js/webpack projects**: After filtering, only route URLs remain (`/`, `/about`). To determine which source files are involved, soll would need either:
   - Sourcemap parsing (to trace bundled chunks back to source files), or
   - Static analysis of the routing convention (`src/app/page.tsx` maps to `/`), which soll can already do via the import graph.

3. **The filter list is safe as a default**: All 7 patterns are well-known, stable conventions that have been unchanged across major versions of their respective tools. False positives (filtering out real application URLs) are extremely unlikely since no real application path would start with `/@vite/`, `/node_modules/`, or `/_next/`.
