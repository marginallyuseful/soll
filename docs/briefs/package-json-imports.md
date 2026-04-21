# Feature Brief — `package.json` `imports` Field Resolution

## Problem

Soll's TypeScript resolver does not handle `#`-prefixed import specifiers. These are
defined by the Node.js [subpath imports](https://nodejs.org/api/packages.html#subpath-imports)
spec via the `"imports"` field in `package.json`. When a file contains
`import { db } from "#db"`, soll classifies `#db` as an external package — producing a
false negative (missing edge).

The `#imports` pattern is increasingly common in modern TypeScript projects. It is used
by Next.js, SvelteKit, and Nuxt scaffolds, and is the Node.js-native alternative to
tsconfig path aliases.

### Concrete scenario

```
// package.json
{
  "imports": {
    "#db": "./src/db.ts",
    "#utils/*": "./src/utils/*.ts"
  }
}

// src/app/handler.ts
import { db } from "#db"
import { format } from "#utils/format"
//                      ^^^^^^^^^^^^^^^
// Node.js resolves:  ./src/utils/format.ts
// Soll:              External { package_name: "#utils/format" }  (edge dropped)
```

### Secondary problem: incomplete condition priority

The existing `CONDITION_PRIORITY` for `exports` resolution is `["types", "import", "default"]`.
This is missing several Node.js conditions: `node`, `require`, `module-sync`. This causes
incorrect resolution when conditions are nested:

```json
{
  "exports": {
    ".": {
      "node": {
        "import": "./src/index.ts",
        "require": "./src/index.cjs"
      },
      "default": "./src/fallback.ts"
    }
  }
}
```

With the current priority, the `node` branch is silently skipped and `default` is used
instead. This affects both `exports` and `imports` resolution.

---

## Scope

### In scope

- Parse the `"imports"` field from `package.json` (same structure as `exports`)
- Resolve `#`-prefixed specifiers through the nearest parent `package.json`'s imports map
- Subpath patterns with wildcards (e.g. `"#utils/*": "./src/utils/*.ts"`)
- Conditional imports (nested condition maps)
- Null exclusion patterns (e.g. `"#internal/*": null`)
- Expand `CONDITION_PRIORITY` to include `node`, `require`, `module-sync` (benefits both
  `exports` and `imports`)

### Out of scope

- `node-addons` condition (native C++ addons don't participate in the import graph)
- Custom user-defined conditions (e.g. `"development"`, `"production"`) — these require
  runtime configuration that soll doesn't have
- CommonJS-specific resolution (soll is ESM-only)

---

## Design

### `#` specifier detection

A specifier starting with `#` (but not `#/`) is a subpath import. This check is added as
a new step in `TypeScriptResolver::resolve()`, after relative imports and tsconfig paths,
but **before** workspace package lookup:

```
1.   Relative (./  ../)         — extension probing
1.5  tsconfig paths             — alias expansion
1.7  #imports                   — package.json imports field   ← NEW
2.   Workspace package          — exact name match
3.   Workspace subpath          — @scope/pkg/sub/path
4.   External                   — third-party fallback
```

### Package.json discovery for `#imports`

Node.js resolves `#` specifiers against the **closest parent `package.json`** that contains
an `"imports"` field. There is no merging or inheritance — if the closest `package.json`
doesn't have `imports`, or the specifier doesn't match, resolution fails.

The resolver already has `package.json` discovery infrastructure (used for workspace
subpath resolution in `resolve_workspace_subpath`). For `#imports`, we walk up from the
importing file's directory to find the nearest `package.json`, parse it, and check for an
`imports` field.

Caching: parsed `package.json` results should be cached per directory (similar to
`TsconfigStore`) to avoid redundant I/O. The existing `PackageJson::from_path` can be
wrapped in a discovery cache.

### Reuse of `ExportsField` infrastructure

The `imports` field uses the exact same JSON structure as `exports`:
- String values, maps (condition keys or subpath patterns), arrays (fallbacks), null (exclusion)
- Wildcard matching with `*` substitution
- Conditional resolution with nested condition maps

The existing types and functions are reused directly:
- `ExportsField` enum — represents the parsed structure
- `resolve_exports_value()` — resolves a subpath through the map
- `resolve_exports_types_only()` — types-first resolution
- `match_exports_pattern()` — wildcard matching
- `substitute_pattern()` — wildcard substitution
- `resolve_to_string()` — conditional map walking

The `PackageJson` struct gains a new `imports: Option<ExportsField>` field, parsed from
the `"imports"` key in `from_path()`.

### Resolution methods

Two new methods on `PackageJson`, mirroring the exports API:

- `resolve_import(specifier)` — resolve a `#` specifier through the imports map
- `resolve_import_types_only(specifier)` — types-first resolution for source entry points

These delegate to the existing `resolve_exports_value` / `resolve_exports_types_only`
with the specifier passed as-is (imports keys use `#` prefix, not `.` prefix).

### Condition priority expansion

`CONDITION_PRIORITY` is expanded from:

```rust
const CONDITION_PRIORITY: &[&str] = &["types", "import", "default"];
```

to:

```rust
const CONDITION_PRIORITY: &[&str] = &[
    "types",
    "import",
    "module-sync",
    "node",
    "default",
    "require",
];
```

Rationale for ordering:
1. `types` — source-level `.ts` files (soll is a source analyzer)
2. `import` — ESM entry point (soll is ESM-only)
3. `module-sync` — ESM that's also require()-able
4. `node` — Node.js environment (matches for any Node.js context)
5. `default` — generic fallback
6. `require` — CJS entry point (low priority since soll is ESM-only, but still valid)

`node-addons` is excluded — native addons don't participate in the import graph.

This change applies globally and improves both `exports` and `imports` resolution,
including nested conditions.

### Error handling

When a `#` specifier doesn't match any entry in the nearest `package.json`'s imports map
(or no `package.json` with imports is found), the resolver returns an `UnresolvedImport`
diagnostic — consistent with how other unresolved specifiers are handled. The specifier
does **not** fall through to workspace/external resolution, since `#` specifiers are
scoped exclusively to the imports field per the Node.js spec.

---

## Verification

### Unit tests

1. **Simple `#` specifier** — `#db` maps to `./src/db.ts`, resolves correctly
2. **Wildcard pattern** — `#utils/*` maps to `./src/utils/*.ts`, `#utils/format` resolves
3. **Conditional imports** — `#dep` with `{ "node": { "import": "..." } }` resolves through
   nested conditions
4. **Types-first resolution** — `#dep` with `{ "types": "./src/dep.d.ts", "import": "./dist/dep.js" }`
   prefers the types entry
5. **Null exclusion** — `#internal/*` mapped to `null` blocks resolution
6. **No match** — `#unknown` returns `UnresolvedImport` error, does not fall through to external
7. **No imports field** — nearest `package.json` has no `imports`, returns error
8. **Package.json scoping** — in a monorepo, each package resolves against its own `package.json`,
   not the root

### Condition priority tests (shared with exports)

9. **`node` condition recognized** — nested `node.import` resolves correctly
10. **`require` condition recognized** — resolves as last resort
11. **`module-sync` condition recognized** — resolves between `import` and `node`
12. **Priority order** — `types` beats `import` beats `node` beats `default`

### OSS oracle repos

| Repository | Expected impact |
|------------|----------------|
| Effect-TS/effect | Check for `#imports` usage — may reduce missing edges |
| vercel/turborepo | Check for `#imports` usage |
| shadcn-ui/ui | Unlikely to use `#imports` (uses tsconfig paths) |
| All existing repos | Must remain PASS (no regressions) |

Run `cargo xtask verify --post-plan` after implementation to confirm no regressions.
