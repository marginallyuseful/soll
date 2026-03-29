# Feature Brief 09 — Workspace Package Source Entry Resolution

## Problem

When resolving workspace package imports (e.g. `import { x } from '@trpc/server'`), filescope
resolves to whichever path `package.json` declares as `"main"` — typically a dist artifact like
`dist/index.cjs` or `dist/development/index.js`. This creates ~300 extra edges in the oracle
comparison, pointing into build output directories instead of source files.

The root cause is in `resolve_workspace_package()` (`crates/resolver/src/typescript.rs:38-44`):
it blindly joins `pkg.path` with `pkg.main_entry`, which is populated directly from the `"main"`
field of `package.json` during pnpm workspace discovery (`crates/resolver/src/pnpm_discovery.rs:99`).

For a static analysis tool that operates on source code, resolving to dist artifacts is incorrect —
the source `.ts` file is the meaningful target for affected-set computation. The TypeScript compiler
itself (via `ts.resolveModuleName` with `bundler` resolution) resolves to source when source is
available, which is why the oracle comparison flags these as extra edges.

**Oracle impact:** ~300 extra edges across trpc, react-router, and radix-ui.

---

## Desired outcome

Workspace package imports resolve to source entry points (`.ts`/`.tsx` files) when they exist,
falling back to the declared `main`/`exports` value only when no source alternative is found.

```rust
// Before: always uses main verbatim
resolve_workspace_package("@trpc/server", &topology)
// → packages/server/dist/index.cjs  ← wrong

// After: prefers source entry point
resolve_workspace_package("@trpc/server", &topology)
// → packages/server/src/index.ts    ← correct
```

```bash
# Oracle comparison shows zero extra edges from dist resolution
cargo xtask check-repo --repo trpc
# → extra_edges from dist artifacts: 0
```

---

## Design

### Strategy: `types`/`typesVersions` field as source hint

TypeScript's `bundler` resolution checks `"types"` (and `"typings"`) fields in `package.json`,
which typically point to source or declaration files rather than JS dist artifacts. Many workspace
packages declare:

```json
{
  "main": "dist/index.cjs",
  "types": "src/index.ts",
  "exports": {
    ".": {
      "import": "./dist/index.mjs",
      "require": "./dist/index.cjs",
      "types": "./src/index.ts"
    }
  }
}
```

The resolution priority for workspace packages should be:

1. `exports["."]["types"]` — conditional `types` export (highest fidelity)
2. `"types"` field — top-level types entry
3. `"typings"` field — deprecated alias for `"types"`
4. **Source probing** — check `src/index.ts`, `src/index.tsx` relative to package root
5. `"main"` field — current behavior (fallback)
6. `exports["."]["import"]` then `exports["."]["default"]` — current `entry_point()` fallback

Steps 1-4 prefer source; steps 5-6 are the existing fallback. Source probing (step 4) catches
packages that don't declare `types` but have a conventional `src/` layout.

### Changes to `PackageJson` (`crates/resolver/src/types.rs`)

Add parsing of `"types"` and `"typings"` fields:

```rust
pub struct PackageJson {
    pub name: Option<String>,
    pub main: Option<String>,
    pub types: Option<String>,       // NEW
    pub exports: Option<ExportsField>,
    pub dependencies: HashMap<String, String>,
    pub dev_dependencies: HashMap<String, String>,
}
```

Add a new method `source_entry_point()` that implements the priority chain above.

Add `"types"` to the condition priority for conditional exports resolution:

```rust
const CONDITION_PRIORITY: &[&str] = &["types", "import", "default"];
```

### Changes to `WorkspacePackage` (`crates/core/src/workspace.rs`)

Add a `source_entry` field alongside `main_entry`:

```rust
pub struct WorkspacePackage {
    pub name: String,
    pub path: PathBuf,
    pub main_entry: Option<String>,
    pub source_entry: Option<String>,  // NEW — from types/typings/source probing
}
```

### Changes to `PnpmWorkspaceDiscovery` (`crates/resolver/src/pnpm_discovery.rs`)

Populate `source_entry` during discovery using `PackageJson::source_entry_point()`.

### Changes to `resolve_workspace_package()` (`crates/resolver/src/typescript.rs`)

Prefer `source_entry` over `main_entry`:

```rust
pub fn resolve_workspace_package(specifier: &str, topology: &WorkspaceTopology) -> Option<PathBuf> {
    let pkg = topology.find_by_name(specifier)?;
    let entry = pkg.source_entry.as_ref().or(pkg.main_entry.as_ref());
    Some(match entry {
        Some(e) => pkg.path.join(e),
        None => pkg.path.clone(),
    })
}
```

### Source probing (`crates/resolver/src/types.rs`)

When neither `types` nor `typings` is declared, probe for conventional source entry points:

```rust
fn probe_source_entry(pkg_dir: &Path) -> Option<String> {
    for candidate in &["src/index.ts", "src/index.tsx"] {
        if pkg_dir.join(candidate).is_file() {
            return Some(candidate.to_string());
        }
    }
    None
}
```

This is called during discovery (not at resolve time) to avoid per-import filesystem hits.

---

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/resolver/src/types.rs` | update | Add `types` field to `PackageJson`, add `source_entry_point()` method, add `"types"` to condition priority |
| `crates/core/src/workspace.rs` | update | Add `source_entry` field to `WorkspacePackage` |
| `crates/resolver/src/pnpm_discovery.rs` | update | Populate `source_entry` during discovery |
| `crates/resolver/src/typescript.rs` | update | Prefer `source_entry` over `main_entry` in `resolve_workspace_package()` |
| `crates/resolver/tests/source_entry_tests.rs` | create | Tests for source entry resolution priority |

---

## Task breakdown

### SER-001 — Parse `types`/`typings` fields in `PackageJson`

**Deliverable:** Updated `PackageJson` struct with `types` field, parsed from `package.json`.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- `PackageJson` has a `pub types: Option<String>` field
- `from_path()` reads both `"types"` and `"typings"` keys (preferring `"types"`)
- Existing `entry_point()` behavior is unchanged
- New `source_entry_point()` method returns `types` when present, falls back to `main`

---

### SER-002 — Add `"types"` condition to exports resolution

**Deliverable:** `CONDITION_PRIORITY` includes `"types"` before `"import"`.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- `CONDITION_PRIORITY` is `["types", "import", "default"]`
- `source_entry_point()` uses `resolve_exports_value` with the `"types"` condition active
- A package with `exports: { ".": { "types": "./src/index.ts", "import": "./dist/index.mjs" } }` resolves source entry to `./src/index.ts`

---

### SER-003 — Add `source_entry` to `WorkspacePackage`

**Deliverable:** `WorkspacePackage` gains `source_entry: Option<String>`.

**Test filter:** `source_entry`
**Context files:** `crates/core/src/workspace.rs`, this brief

**Smart criteria:**
- `WorkspacePackage` has `pub source_entry: Option<String>`
- All existing construction sites compile (update constructors in tests and discovery)

---

### SER-004 — Populate `source_entry` in pnpm discovery

**Deliverable:** `PnpmWorkspaceDiscovery` populates `source_entry` from `PackageJson::source_entry_point()`, with source probing fallback.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/pnpm_discovery.rs`, `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- Discovery reads `types`/`typings` from `package.json` and stores in `source_entry`
- When `types`/`typings` is absent, probes for `src/index.ts` and `src/index.tsx`
- When no source entry is found, `source_entry` is `None`

---

### SER-005 — Prefer `source_entry` in workspace package resolution

**Deliverable:** `resolve_workspace_package()` returns `source_entry` path when available, falling back to `main_entry`.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/typescript.rs`, `crates/core/src/workspace.rs`, this brief

**Smart criteria:**
- Package with `source_entry: Some("src/index.ts")` and `main_entry: Some("dist/index.cjs")` resolves to `<pkg>/src/index.ts`
- Package with `source_entry: None` and `main_entry: Some("dist/index.cjs")` resolves to `<pkg>/dist/index.cjs` (unchanged)
- Package with both `None` resolves to `<pkg>` (unchanged)

---

## Verification

```bash
# 1. All existing tests pass (no regressions)
cargo xtask verify

# 2. New source entry tests pass
cargo xtask verify --filter source_entry

# 3. Oracle comparison shows reduced extra edges
cargo xtask check-repo --repo radix-ui
# → extra edges from dist artifacts eliminated
```

---

## Out of scope

- Resolving subpath exports (e.g. `@trpc/server/adapters/fetch`) — separate concern
- `tsconfig.json` `paths` alias resolution — separate feature
- Non-pnpm workspace discovery (npm, yarn) — separate feature
- Changing how `main_entry` is used outside the resolver (e.g. store, CLI)
- Removing `main_entry` from `WorkspacePackage` — it remains as fallback
