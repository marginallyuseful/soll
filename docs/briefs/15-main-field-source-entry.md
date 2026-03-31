# Feature Brief 15 — Respect `main` Field for TypeScript Source Entries

## Problem

When a workspace package's `package.json` declares a `main` field pointing to a
TypeScript source file (e.g. `"main": "src/env-config.ts"`), filescope ignores it.
Instead, `probe_source_entry()` finds `src/index.ts` and returns that as the entry
point. The oracle follows TypeScript's resolution, which respects the `main` field.

### Concrete scenario

```json
// libs/env-config/package.json
{
  "name": "@internal/env-config",
  "main": "src/env-config.ts"
}
```

```
// libs/env-config/src/index.ts (barrel file)
export * from "./env-config"

// libs/env-config/src/env-config.ts (actual module)
export function loadEnv() { ... }
```

Oracle resolves: `apps/team-sync/src/env.ts → libs/env-config/src/env-config.ts`
Filescope resolves: `apps/team-sync/src/env.ts → libs/env-config/src/index.ts`

### Impact

| Repository | Missing edges | Extra edges |
|------------|-------------:|-----------:|
| Personio-Internal/github | 19 | 20 |

**Severity:** Low. The barrel file (`index.ts`) re-exports from `env-config.ts`, so
the affected set is not impacted. This is a precision issue — the edge target is
wrong, but change propagation still works because the barrel imports the real module.

---

## Scope

### In scope

- When `package.json` has a `main` field pointing to a `.ts` or `.tsx` file, use it
  as the source entry point
- Prefer `main` over `probe_source_entry()` when `main` is a TypeScript source file
- Continue using probing when `main` points to a `.js`/`.cjs`/`.mjs` file (dist
  artifact) or is absent

### Out of scope

- Changing `exports` field resolution (already correct and takes priority)
- Changing `types`/`typings` field handling
- Handling `main` fields that point to `.d.ts` files

---

## Design

### Resolution priority order (current)

```
1. exports["."]  →  resolve to source file
2. types / typings  →  remap .d.ts to .ts
3. probe_source_entry()  →  src/index.ts, lib/index.ts, etc.
4. main (only if probe fails)
```

### Resolution priority order (proposed)

```
1. exports["."]  →  resolve to source file
2. types / typings  →  remap .d.ts to .ts
3. main (if present and points to .ts/.tsx)  →  use directly    ← NEW
4. probe_source_entry()  →  src/index.ts, lib/index.ts, etc.
5. main (if present and points to .js)  →  remap to .ts
```

The key change is checking `main` **before** probing when `main` points to a
TypeScript source file. This ensures explicit `main` declarations are respected
over heuristic probing.

---

## Verification

### Oracle repos

| Repository | Expected result |
|------------|----------------|
| Personio-Internal/github | 19 → 0 missing, 20 → 0 extra |
| Effect-TS/effect | Remains PASS |
| radix-ui/primitives | Remains PASS |

### Test scenarios

1. **`main` points to `.ts` file** — `"main": "src/env-config.ts"` resolves to that
   file, not `src/index.ts`
2. **`main` points to `.js` file** — `"main": "dist/index.js"` falls through to
   probing (existing behavior preserved)
3. **`main` absent** — falls through to probing (existing behavior preserved)
4. **`exports` takes priority** — when both `exports` and `main` are present,
   `exports` wins
