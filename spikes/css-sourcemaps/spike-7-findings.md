# Spike 7 Findings: CSS Sourcemap Resolution

## Hypothesis

CSS sourcemaps from Sass, CSS Modules, and Tailwind use the same `sources[]`/`sourceRoot` conventions as JS sourcemaps, and the existing `normalizeToGitRelative` algorithm resolves them without modification.

**Verdict: CONFIRMED for dev mode. NOT APPLICABLE for production.**

## Key Findings

### 1. Vite production builds do NOT generate CSS sourcemaps

`build.sourcemap: true` only generates `.js.map` files. No `.css.map` files are produced. No inline sourcemaps in production CSS. CSS source files also do not appear in JS sourcemaps. This means **production builds cannot map CSS back to source files via sourcemaps**.

### 2. Dev mode CSS sourcemaps use identical conventions to JS sourcemaps

In Vite dev mode (with `css.devSourcemap: true`), all CSS types produce inline base64 sourcemaps with **absolute filesystem paths** in `sources[]`:

| CSS Type | `sourceRoot` | `sources[]` format | Protocol prefix |
|----------|-------------|-------------------|----------------|
| Plain CSS | undefined | Absolute path | None |
| SCSS | `""` (empty) | Absolute path | None |
| CSS Modules | undefined | Absolute path | None |
| Tailwind v4 | undefined | Absolute path | None |

The resolution algorithm `path.relative(gitRoot, absoluteSource)` works for all four types -- **identical to how JS sourcemaps are resolved**.

### 3. CSS is served as JS modules in dev mode

Vite transforms CSS imports into JS modules that inject `<style>` tags via HMR:

```
import "/src/plain.css"
```

becomes an HTTP request for `/src/plain.css` which returns JavaScript containing:
```js
const __vite__css = ".plain-container { ... } /*# sourceMappingURL=data:... */"
__vite__updateStyle(__vite__id, __vite__css)
```

**Implication for `page.on('response')`:** CSS files ARE captured as HTTP responses, but with JavaScript content. The URL paths map directly to source file paths.

### 4. Transitive CSS dependencies require sourcemap parsing

| Pattern | Separate HTTP request? | Appears in sourcemap `sources[]`? |
|---------|----------------------|----------------------------------|
| JS imports CSS (`import "./styles.css"`) | Yes | Yes |
| CSS `@import './base.css'` | No (inlined at transform time) | Yes (in parent's sourcemap) |
| SCSS `@use 'variables'` | No (resolved by Sass) | Yes (in parent's sourcemap) |
| Tailwind `@import "tailwindcss"` | No | Yes (points to `node_modules/tailwindcss/index.css`) |

**URL-only recording misses transitive CSS dependencies.** If `plain.css` has `@import './base.css'`, only `/src/plain.css` appears as an HTTP request. `base.css` only appears in the sourcemap. Same for SCSS partials.

### 5. URL-to-source path mapping

In dev mode, the URL path directly maps to the source file:

```
URL:       http://localhost:5173/src/plain.css
Strip origin: /src/plain.css
Strip slash:  src/plain.css   (relative to project root)
```

**Caveat for monorepos:** If `gitRoot=/repo` and `projectRoot=/repo/packages/app`, then URL `/src/App.css` maps to `packages/app/src/App.css` relative to git root. The project-to-git offset must be applied.

## Recommendations

### For the recording mechanism (Playwright fixture)

1. **URL-only recording is sufficient for top-level CSS files.** The `page.on('response')` approach from Spike 1 captures all CSS module requests. URL stripping gives the source path.

2. **Sourcemap parsing is needed for CSS `@import` and SCSS `@use` resolution.** Two options:
   - **Option A (simpler):** Read sourcemaps from the filesystem post-test, same as JS sourcemaps. CSS files on disk can be parsed for `@import`/`@use` statements.
   - **Option B (more complete):** Parse the response body for the inline base64 sourcemap. This captures everything the preprocessor resolved.

3. **Recommendation: Option A (filesystem resolution).** The existing `soll` parser already handles import graph construction. Adding CSS/SCSS `@import`/`@use` to the parser is more robust than parsing sourcemaps from response bodies.

### For the normalizeToGitRelative algorithm

**No changes needed.** CSS sourcemaps in Vite dev mode use the same absolute-path convention as JS sourcemaps. The existing algorithm handles them correctly.

### For production builds

Production CSS sourcemaps are not available from Vite. This is acceptable because soll's Playwright integration targets dev/test servers (Vite dev mode), not production builds. The static import graph parser handles production analysis.

## Experiment Details

### Setup

- Vite 6.4.2 with `@vitejs/plugin-react`
- Sass 1.99.0 (dart-sass)
- Tailwind CSS 4.2.2 with `@tailwindcss/vite`
- CSS Modules via Vite's built-in support
- `css.devSourcemap: true` in vite config

### Files tested

- `src/plain.css` -- plain CSS with `@import './base.css'`
- `src/styles.scss` -- SCSS with `@use 'variables'` (partial)
- `src/component.module.css` -- CSS Modules
- `src/tailwind.css` -- Tailwind v4 via `@import "tailwindcss"`
- `src/base.css` -- CSS imported via `@import`
- `src/_variables.scss` -- SCSS partial

### Evidence: Dev mode sourcemap content

**plain.css** (with `@import './base.css'`):
```json
{
  "sources": [
    "/abs/path/src/base.css",
    "/abs/path/src/plain.css"
  ],
  "sourceRoot": undefined
}
```

**styles.scss** (with `@use 'variables'`):
```json
{
  "sources": [
    "/abs/path/src/styles.scss",
    "/abs/path/src/_variables.scss"
  ],
  "sourceRoot": ""
}
```

**component.module.css**:
```json
{
  "sources": [
    "/abs/path/src/component.module.css"
  ],
  "sourceRoot": undefined
}
```

**tailwind.css**:
```json
{
  "sources": [
    "/abs/path/node_modules/tailwindcss/index.css"
  ],
  "sourceRoot": undefined
}
```

### Evidence: Production build

```
dist/
  assets/
    index-AuB4LOmi.css      (no sourcemap reference)
    index-BzQVHp3Z.js
    index-BzQVHp3Z.js.map   (JS sourcemap only, no CSS sources)
  index.html
```

No `.css.map` file produced. No `sourceMappingURL` comment in CSS output.
