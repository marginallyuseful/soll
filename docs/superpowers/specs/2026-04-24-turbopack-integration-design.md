# Turbopack Integration Design

## Context

Soll ships `@marginallyuseful/soll-vite`, a Vite plugin that extracts chunk→source mappings from Vite's module graph via the `writeBundle` hook. These mappings feed the `BundlerReducer` pipeline, enabling browser test selection: changed source → affected chunk → affected test.

Turbopack (the default bundler in Next.js 15+) has no plugin API — no `writeBundle` equivalent, no compilation hooks, no programmatic access to the module graph. A spike (PR #68) confirmed that post-build sourcemap scanning produces identical `ChunkEntry[]` data from Turbopack builds, covering all chunk types (client, server RSC, server SSR) with 6/6 source file recovery.

This spec defines a new `@marginallyuseful/soll-turbopack` package that scans Turbopack production build output and writes chunk→source mappings via the plugin-scoped API (`addNode`/`addEdge`/`commit`).

## Scope

**In scope:**
- Post-build sourcemap scanner for Turbopack production builds
- Path normalization for `turbopack:///[project]/` protocol prefix
- CLI entry point for CI pipelines
- Programmatic API for use from test setup scripts

**Out of scope:**
- Dev mode inline base64 sourcemaps (no eager compilation option exists; deferred)
- Webpack prefix handling (`webpack://_N_E/`)
- Replacing the Vite plugin
- Playwright test setup for the landing page (separate task)

## Package structure

```
packages/turbopack/
  src/
    index.ts                         — Public API + CLI entry point
    scanner.ts                       — Walk .next/, find JS+sourcemaps, produce entries
    path-normalize.ts                — Strip turbopack prefixes, normalize to git-relative
    __tests__/
      scanner.test.ts                — End-to-end extraction with mock filesystem + mock Soll
      path-normalize.test.ts         — Unit tests for prefix stripping and filtering
  package.json
  tsconfig.json
  README.md
```

## Public API

```ts
export interface ScanTurbopackOptions {
  /** Path to .next/ build output directory. */
  buildDir: string;
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Scans a Turbopack production build and writes chunk→source mappings
 * to the soll bundler plugin store.
 */
export function scanTurbopack(options: ScanTurbopackOptions): void;
```

### CLI

```bash
# As npm bin (package.json "bin" field)
soll-turbopack [buildDir]
soll-turbopack .next/
soll-turbopack              # defaults to .next/

# Typical CI usage
next build && soll-turbopack
```

The CLI is a thin wrapper: parse argv, call `scanTurbopack()`, exit 0 on success, exit 1 with error message on failure.

## Scanner algorithm

### Step 1: Find JS files with sourcemaps

Walk `buildDir` recursively for `.js` files. For each JS file:

1. Read the file content.
2. Extract the `//# sourceMappingURL=<ref>` comment.
3. Resolve `<ref>` relative to the JS file's directory → `.map` file path.
4. Fallback: try `<jsFile>.map` if no `sourceMappingURL` found.
5. Skip if no `.map` file resolves.

Turbopack uses **split naming** for client chunks: the JS file has a content hash for caching, but `sourceMappingURL` references a `.map` file with a different hash. The scanner must follow the comment, not assume `foo.js` → `foo.js.map`.

### Step 2: Parse sourcemaps

For each `.map` file, parse JSON and extract source paths:

- **Standard sourcemaps**: read `sources[]` directly.
- **Index sourcemaps** (entry points like `page.js.map`): iterate `sections[].map.sources[]` and collect all sources.
- Skip maps with zero sources after filtering.

### Step 3: Normalize paths

Each source string from the sourcemap is processed through these rules:

| Pattern | Action |
|---|---|
| `turbopack:///[project]/<path>` | Strip prefix → `<path>` is workspace-relative |
| `turbopack:///[next]/...` | Discard (Next.js framework internal) |
| `turbopack:///[turbopack]/...` | Discard (Turbopack runtime) |
| `<path>/__nextjs-internal-proxy.mjs` | Strip suffix → real file path (RSC proxy) |
| `?<hash>` (query-string only) | Discard (anonymous virtual module) |
| Contains `node_modules/` | Discard (external dependency) |

### Step 4: Write to plugin store

For each chunk with at least one normalized source file:

```ts
const chunkPath = path.relative(gitRoot, jsFilePath);   // git-root-relative
const contentHash = sha256(jsContent).subarray(0, 8);    // 8-byte hex string

soll.addNode(chunkPath, {
  plugin: "bundler",
  annotations: { type: "chunk", contentHash: contentHash.toString("hex") },
});

for (const sourcePath of sourceFiles) {
  soll.addEdge(chunkPath, sourcePath, { plugin: "bundler" });
}
```

After all chunks are processed:

```ts
soll.commit("bundler");
```

This writes a `PluginSnapshot` to `.git/soll/plugins/bundler/data`, which the `BundlerReducer` reads on the next graph build.

## Path normalization detail

The `turbopack:///[project]/` prefix maps to the git repository root. After stripping:

- Paths are already workspace-relative in a standard project layout.
- In worktree setups, the prefix may include the worktree path — `path.relative(gitRoot, resolvedPath)` handles this.

Exported functions:

```ts
/**
 * Normalizes a Turbopack sourcemap source entry to a git-root-relative path.
 * Returns null if the source should be discarded.
 */
export function normalizeTurbopackSource(source: string): string | null;

/**
 * Returns true if the path should be included (not framework/runtime/node_modules).
 */
export function isUserSource(normalizedPath: string): boolean;
```

## Configuration requirements

The Next.js project must have `productionBrowserSourceMaps: true` in `next.config` for client-side `.map` files. Server-side chunks always have sourcemaps regardless of this setting.

```ts
// next.config.ts
const nextConfig: NextConfig = {
  productionBrowserSourceMaps: true,
};
```

The scanner logs a warning if it finds JS files in `static/chunks/` with no corresponding `.map` files, as this likely indicates missing config.

## Testing strategy

### path-normalize.test.ts

Pure unit tests, no I/O:

- `turbopack:///[project]/src/app.tsx` → `src/app.tsx`
- `turbopack:///[next]/dist/compiled/react/index.js` → `null`
- `turbopack:///[turbopack]/runtime.js` → `null`
- `src/components/Card.tsx/__nextjs-internal-proxy.mjs` → `src/components/Card.tsx`
- `?5cc3` → `null`
- Path containing `node_modules/` → `null`

### scanner.test.ts

Mock filesystem (fake JS files with `sourceMappingURL` comments, fake `.map` files) and mock Soll NAPI class. Same pattern as `packages/vite/src/__tests__/index.test.ts`:

- Captures `addNode`/`addEdge`/`commit` calls
- Verifies correct chunk paths, content hashes, source file lists
- Tests: single chunk, multiple chunks, mixed chunk types (client + server), chunks with no user sources (vendor-only), missing `.map` file fallback, index sourcemap format

## CI integration

Typical usage in a Next.js project:

```bash
next build
soll-turbopack .next/
npx playwright test
```

The Playwright fixture (`@soll/playwright`) reads the bundler snapshot via `enable: ["bundler", "browser-test"]` — no changes to the fixture needed.

## Dependencies

- `@marginallyuseful/soll-native` (workspace) — for `Soll`, `getGitRoot`
- No external sourcemap parsing library — JSON.parse is sufficient since we only read `sources[]`, not mappings
- `crypto` (Node built-in) — SHA-256 for content hashing

Peer dependencies: none. This package is used as a build tool, not a bundler plugin.
