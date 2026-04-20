# Spike 3: Server-Side Route Coverage via Route Plugins

## Hypothesis

Client-side sourcemaps miss server-only code (Server Components, loaders, server-only imports). Route plugins that map document navigations to route module files, combined with soll's import graph, can cover these server-side transitive dependencies.

## Experimental Setup

Two minimal apps were created and built with sourcemaps enabled:

1. **Next.js App Router** (v15.5.15) with `productionBrowserSourceMaps: true`
   - Server Component (`app/checkout/page.tsx`) importing `lib/db.ts` and `lib/cart.ts`
   - Layout (`app/checkout/layout.tsx`) importing `lib/auth.ts`
   - API route (`app/api/orders/route.ts`) importing `lib/db.ts`
   - Leaf dependency chain: `lib/db.ts` -> `lib/connection.ts`

2. **Remix** (v2.17.4) with Vite `build.sourcemap: true`
   - Route with loader (`app/routes/orders.tsx`) importing `app/lib/db.server.ts`
   - Leaf dependency chain: `app/lib/db.server.ts` -> `app/lib/connection.server.ts`

## Finding 1: Client Sourcemaps Miss All Server Code

### Next.js App Router

**Zero app source files appear in any client sourcemap.** All 9 client `.map` files were analyzed. None contain references to:
- `app/page.tsx`, `app/checkout/page.tsx`, `app/checkout/layout.tsx`
- `app/api/orders/route.ts`
- `lib/db.ts`, `lib/cart.ts`, `lib/auth.ts`, `lib/connection.ts`

This is because Server Components are rendered on the server and deliver RSC payload (not JavaScript) to the browser. Even `lib/cart.ts`, a utility with no server-specific code, is absent because its only consumer is a Server Component.

The client sourcemaps only contain Next.js framework code (router, error boundaries, etc.) and pages infrastructure.

### Remix

Route module **files** (e.g., `app/routes/orders.tsx`) appear as sourcemap sources in client chunks, but only the **component code** (the default export) is bundled. The loader function and all `.server.ts` imports are completely tree-shaken:

| Client sourcemap | Sources (app files) |
|---|---|
| `_index-DvWKyPq7.js.map` | `app/routes/_index.tsx` |
| `root-Bk9Fpudo.js.map` | `app/root.tsx` |
| `orders-DW9_k-UT.js.map` | `app/routes/orders.tsx` |
| `components-BeQGRsxk.js.map` | (none — framework only) |
| `entry.client-CrSUEN2T.js.map` | (none — framework only) |

The `orders-DW9_k-UT.js` client chunk contains only:
```js
import{w as d,n as r}from"./components-BeQGRsxk.js";
function i(){const{orders:e}=d();return r.jsxs("div",{...})}
export{i as default};
```

No trace of `loader`, `query`, `db.server`, or `connection.server`.

**Files that NEVER appear in client sourcemaps:**
- `app/lib/db.server.ts`
- `app/lib/connection.server.ts`

The server sourcemap (`build/server/index.js.map`) contains all files including `.server.ts` modules.

## Finding 2: Route Manifest Construction

### Next.js App Router

Next.js generates `.next/server/app-paths-manifest.json`:

```json
{
  "/_not-found/page": "app/_not-found/page.js",
  "/api/orders/route": "app/api/orders/route.js",
  "/page": "app/page.js",
  "/checkout/page": "app/checkout/page.js"
}
```

The route manifest can also be derived statically from the filesystem convention:
- `app/**/page.tsx` -> page routes
- `app/**/layout.tsx` -> layouts (composed by framework, not imported by pages)
- `app/**/route.ts` -> API routes
- `app/**/loading.tsx`, `app/**/error.tsx` -> special files

**Manually constructed route manifest:**

| URL Pattern | Route Files |
|---|---|
| `/` | `app/page.tsx`, `app/layout.tsx` |
| `/checkout` | `app/checkout/page.tsx`, `app/checkout/layout.tsx`, `app/layout.tsx` |
| `/api/orders` | `app/api/orders/route.ts` |

### Remix

Remix uses flat-file routing convention (`app/routes/<name>.tsx`):

| URL Pattern | Route File |
|---|---|
| `/` | `app/routes/_index.tsx` |
| `/orders` | `app/routes/orders.tsx` |

Root layout: `app/root.tsx` (all routes)

## Finding 3: soll Import Graph Covers Server-Side Transitive Deps

### Next.js: `app/checkout/page.tsx`

```
soll inspect app/checkout/page.tsx
  -> imports: lib/db.ts, lib/cart.ts
  -> lib/db.ts imports: lib/connection.ts
  -> Transitive closure: {page.tsx, db.ts, cart.ts, connection.ts}
```

All server-side dependencies are reachable. soll correctly resolves the entire chain.

### Next.js: `app/checkout/layout.tsx`

```
soll inspect app/checkout/layout.tsx
  -> imports: lib/auth.ts
  -> Transitive closure: {layout.tsx, auth.ts}
```

### Next.js: `app/api/orders/route.ts`

```
soll inspect app/api/orders/route.ts
  -> imports: lib/db.ts
  -> lib/db.ts imports: lib/connection.ts
  -> Transitive closure: {route.ts, db.ts, connection.ts}
```

### Remix: `app/routes/orders.tsx`

```
soll inspect app/routes/orders.tsx
  -> imports: app/lib/db.server.ts (+ @remix-run/node, @remix-run/react)
  -> app/lib/db.server.ts imports: app/lib/connection.server.ts
  -> Transitive closure: {orders.tsx, db.server.ts, connection.server.ts}
```

soll correctly resolves `.server.ts` imports and builds the full transitive closure including all server-only code.

## Finding 4: Gaps — What Route Module + Import Graph Does NOT Cover

### Framework-composed files (CRITICAL)

Layouts in Next.js and root files in Remix are **NOT imported** by route modules. They are composed by the framework at runtime. A route plugin must know the framework's composition rules:

| Framework | Composed Files | How to Map |
|---|---|---|
| Next.js | `layout.tsx`, `loading.tsx`, `error.tsx`, `template.tsx` at each segment level | Walk up the directory tree from page.tsx, collecting all special files |
| Remix | `app/root.tsx` | Always include as ancestor of all routes |

For the `/checkout` URL, the route plugin must produce:
- `app/checkout/page.tsx` (from route convention)
- `app/checkout/layout.tsx` (from directory walk — same segment)
- `app/layout.tsx` (from directory walk — root segment)

Then soll's import graph on each of these files covers the rest.

### Middleware (Next.js only)

`middleware.ts` at the project root intercepts all (or matched) requests. It is NOT reachable from any route module. A route plugin should either:
- Always include `middleware.ts` in every route's file set, OR
- Let soll's affected set handle it separately (if middleware.ts changes, all tests re-run)

### Entry files

- Next.js: `instrumentation.ts`, `next.config.ts` — global, not per-route
- Remix: `app/entry.server.tsx`, `app/entry.client.tsx` — global entry points

These are similar to middleware: they affect all routes but aren't imported by any route module.

### Dynamic imports / React.lazy

If a Server Component uses `dynamic()` or `import()`, soll may or may not follow those edges depending on its dynamic import handling. Not tested in this spike but worth verifying.

## Conclusion

The hypothesis is **confirmed**:

1. **Client sourcemaps completely miss server code** — in Next.js App Router, ZERO app files appear in client sourcemaps. In Remix, route files appear but only component code is bundled; all server imports (.server.ts) are absent.

2. **Route plugins can map URLs to route module files** — both frameworks have deterministic filesystem conventions that map URL patterns to source files. Next.js also generates `app-paths-manifest.json` at build time.

3. **soll's import graph from route modules covers all server-side transitive deps** — `soll inspect` correctly resolves the full dependency chain including server-only utilities and `.server.ts` files.

4. **The gap to fill**: Route plugins must handle framework-composed files (layouts, root files) that are NOT in the import graph but ARE part of the route's rendering tree. This requires framework-specific knowledge of composition rules (directory walk for Next.js, root.tsx for Remix).

### Recommended Route Plugin Design

A route plugin for framework X should:
1. Map URL pattern to **entry files** using framework convention (page.tsx, route.ts, etc.)
2. Add **composed files** by walking the framework's composition tree (layouts, error boundaries, etc.)
3. Hand the full file set to soll's import graph for transitive closure
4. Optionally flag global files (middleware, entry points) that affect all routes

This gives complete server-side coverage that client-only sourcemap approaches fundamentally cannot provide.
