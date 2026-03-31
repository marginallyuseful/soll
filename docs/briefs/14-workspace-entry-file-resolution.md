# Feature Brief 14 — Resolve Workspace Packages to Entry Files

## Problem

When filescope's `resolve_workspace_package()` cannot determine a source entry point
for a workspace package, it returns the **package directory path** as the resolution
target. This creates two problems:

1. The directory path is not a real file — it appears as an "extra" edge
2. The correct entry-file edge is missing — a false negative

### Concrete scenario

```
// packages/react-router-dom/package.json
{ "name": "react-router-dom", "main": "dist/index.js" }

// packages/react-router-dom/index.ts  ← actual source entry
export * from "./src/router"

// examples/basic/src/App.tsx
import { BrowserRouter } from "react-router-dom"
```

Oracle resolves: `examples/basic/src/App.tsx → packages/react-router-dom/index.ts`
Filescope resolves: `examples/basic/src/App.tsx → packages/react-router-dom` (directory)

This happens because:
1. `main` points to `dist/index.js` (a build artifact, not source)
2. `probe_source_entry()` checks `src/index.ts` and `lib/index.ts` but **not**
   `index.ts` at the package root
3. When all probes fail, the function returns the directory path as a fallback

### Impact

| Repository | Missing edges | Extra edges | Root cause |
|------------|-------------:|-----------:|------------|
| trpc/trpc | 870 | 382 | Entry file at package root (`src/index.ts` exists but subpath imports fail) |
| remix-run/react-router | 200 | 207 | Entry file at package root (`index.ts`) |
| vercel/turborepo | 0 | 31 | Dist-only packages (no source entry exists) |
| **Total** | **1070** | **620** | |

---

## Scope

### In scope

- Probe `index.ts` / `index.tsx` at the package root as a last-resort candidate
  in `probe_source_entry()`
- Return `None` instead of the directory path when no entry point can be found
- Handle dist-only packages (where no TypeScript source entry exists) by returning
  `None` (treat as external/unresolved)

### Out of scope

> subpath exports should be in scope
- Subpath exports (`exports["./*"]`) — separate concern
- Resolving into `node_modules/` for installed packages
- Changing how `exports["."]` or `types` field resolution works (already correct)

---

## Design

### Fix 1: Add root `index.ts` probe

In `probe_source_entry()`, add `index.ts` and `index.tsx` at the package root as
the final probe candidates, after `src/index.ts` and `lib/index.ts`:

```
Probe order:
1. src/index.ts
2. src/index.tsx
3. lib/index.ts
4. lib/index.tsx
5. index.ts      ← NEW
6. index.tsx      ← NEW
```

### Fix 2: Never return a directory path

When `resolve_workspace_package()` has exhausted all entry point detection strategies
(exports, types, main, probe), return `None` instead of the package directory. This
ensures the edge is dropped (conservative unresolved) rather than pointing at a
non-file.

### Fix 3: Handle dist-only packages

> what will be the behaviour results of this? will changes in these package propagate correctly?

Packages like `@turbo/gen` and `@turbo/workspaces` have `main: "dist/index.js"` with
no source entry. After fix 2, these will correctly resolve to `None` instead of the
directory. The oracle also doesn't resolve these (it can't find source files either),
so the extra edges disappear.

---

## Verification

### Oracle repos

| Repository | Expected result |
|------------|----------------|
| trpc/trpc | 870 → 0 missing, 382 → 0 extra |
| remix-run/react-router | 200 → 0 missing, 207 → 0 extra |
| vercel/turborepo | 31 → 0 extra |
| Effect-TS/effect | Remains PASS |
| radix-ui/primitives | Remains PASS |

### Test scenarios

1. **Root `index.ts` entry** — package with `index.ts` at root resolves to that file
2. **`src/index.ts` preferred** — package with both `src/index.ts` and `index.ts`
   resolves to `src/index.ts`
3. **Dist-only package** — package with `main: "dist/index.js"` and no source entry
   resolves to `None`
4. **No fallback to directory** — when all probes fail, resolution returns `None`
   (not the directory path)
