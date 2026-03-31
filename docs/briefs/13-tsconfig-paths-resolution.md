# Feature Brief 13 — tsconfig `paths` Resolution

## Problem

Filescope's TypeScript resolver does not read or expand tsconfig `compilerOptions.paths`
mappings. Imports using path aliases (e.g. `@/lib/audit`, `~/components/Button`) are
treated as bare specifiers. When the specifier doesn't match a workspace package name,
the import is silently dropped — producing a false negative.

### Concrete scenario

```
// tsconfig.json
{
  "compilerOptions": {
    "baseUrl": ".",
    "paths": { "@/*": ["./*"] }
  }
}

// src/app/page.tsx
import { Button } from "@/components/ui/button"
//                       ^^^^^^^^^^^^^^^^^^^^^^^^
// Oracle resolves:  src/components/ui/button.tsx
// Filescope:        (unresolved — edge dropped)
```

This is the single largest source of false negatives across our OSS test suite:

| Repository | Missing edges | Pattern |
|------------|-------------:|---------|
| shadcn-ui/ui | 8481 | `@/*` → `./*` in `apps/v4/tsconfig.json` |
| vercel/turborepo | 310 | `@/*` → `./*` in `apps/agents/`, `apps/docs/` |
| **Total** | **8791** | |

The `@/*` alias is the default in Next.js, create-react-app, and shadcn/ui scaffolds.
Any monorepo with Next.js apps will hit this issue.

---

## Scope

### In scope

- Discover the nearest `tsconfig.json` for each source file (walk up directory tree)
- Parse `compilerOptions.paths` and `compilerOptions.baseUrl` from tsconfig
- Expand path aliases before attempting file resolution
- Handle `tsconfig.json` `extends` chains (inherit paths from parent configs)
- Cache parsed tsconfig per directory to avoid redundant I/O

### Out of scope

> project references need to work, what does this mean?
- Full TypeScript project references (`references` / `composite`)
- `rootDirs` virtual directory merging
- `typeRoots` / `types` resolution (declaration files)
- `moduleResolution: bundler` mode differences (we follow Node/Node16 semantics)

---

## Design

### Core concept: tsconfig paths as a resolution pre-pass

Path aliases are syntactic rewrites applied before module resolution. When the resolver
encounters a bare specifier like `@/lib/audit`, it should:

1. Find the nearest tsconfig for the importing file
2. Check if any `paths` pattern matches the specifier (e.g. `@/*`)
3. For each matching pattern, substitute the wildcard into all candidate paths
4. Attempt file resolution for each candidate (relative to `baseUrl`)
5. Return the first successful resolution

This is a **pre-pass** — if no paths pattern matches, fall through to existing
resolution (workspace packages, node_modules, etc.).

### tsconfig discovery

For each source file, walk up the directory tree until a `tsconfig.json` is found.
Cache the result per directory so repeated files in the same package reuse the same
config.

When `tsconfig.json` has an `extends` field, follow the chain and merge
`compilerOptions.paths` (child overrides parent). Stop at the first tsconfig that
defines `paths` or when the chain terminates.

### Path matching

TypeScript's `paths` uses glob-like patterns with a single `*` wildcard:

```json
{
  "paths": {
    "@/*": ["./src/*"],
    "~utils": ["./src/utils/index"]
  }
}
```

Matching rules:
- A pattern like `@/*` matches any specifier starting with `@/` — the `*` captures
  the rest
- The captured text replaces `*` in each candidate path
- Patterns without `*` are exact matches
- Multiple candidates are tried in order; first successful resolution wins
- `baseUrl` (default: tsconfig directory) is the root for relative candidates

### Integration point

The paths expansion should be attempted in `TypeScriptResolver::resolve()` after
checking for relative paths and before checking workspace packages. This ensures
that `@/` aliases that resolve to local files are caught before the workspace
package fallback.

### Performance considerations

- tsconfig parsing and caching is per-directory, not per-file
- Path pattern matching is a simple prefix check + wildcard substitution
- The number of `paths` entries is typically small (1–5)
- `extends` chains are typically 1–2 levels deep

---

## Verification

### Oracle repos

| Repository | Expected result |
|------------|----------------|
| shadcn-ui/ui | 8481 → 0 missing edges |
| vercel/turborepo | 310 → 0 missing edges (paths-related subset) |
| Effect-TS/effect | Remains PASS (no paths aliases) |
| radix-ui/primitives | Remains PASS (no paths aliases) |

### Test scenarios

1. **Single `@/*` alias** — `@/lib/foo` resolves to `./lib/foo.ts`
2. **Multiple candidates** — `@/*` maps to `["./src/*", "./lib/*"]`; first match wins
3. **Exact match** — `~config` maps to `["./src/config/index.ts"]`
4. **`extends` inheritance** — child tsconfig inherits paths from parent
5. **`baseUrl` interaction** — paths resolved relative to `baseUrl`, not importing file
6. **No match fallthrough** — specifier that doesn't match any pattern falls through
   to workspace/node_modules resolution
7. **Nested tsconfig** — `apps/v4/tsconfig.json` has different paths than root tsconfig
