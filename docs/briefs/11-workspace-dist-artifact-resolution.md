# Feature Brief 11 — Workspace Dist Artifact Resolution (Residual)

## Problem

The oracle comparison (2026-03-29) reports ~300 extra edges across trpc (246), react-router
(53), and radix-ui (1) where filescope resolves workspace package imports to dist artifacts
(`dist/index.cjs`, `dist/development/index.js`) instead of source `.ts` files.

Brief 09 (Source Entry Resolution, commit `02292be`) already addressed the primary mechanism:
`resolve_workspace_package()` now prefers `source_entry` (from `types`/`typings`/`exports["."]["types"]`
or `src/index.ts` probing) over `main_entry`. However, the oracle report was generated
**before** that fix landed, so many of the ~300 extra edges may already be resolved.

This brief addresses the **residual** gaps — cases where the source entry resolution
from brief 09 is insufficient — and extends source-preference to **subpath exports**.

### Observed failure patterns

**Pattern 1 — Path normalization (`./` prefix in resolved paths):**
```
packages/server/./dist/index.cjs
packages/react-router/./dist/development/index.js
packages/react/primitive/./src/index.ts
```
`resolve_workspace_package()` (typescript.rs:42) joins `pkg.path` with `source_entry`/
`main_entry` verbatim. When `package.json` declares entries with a `./` prefix (standard
in `exports`), the join produces non-canonical paths like `packages/server/./src/index.ts`.
Note: `resolve_workspace_subpath()` already strips `./` at line 153, so this only affects
root package resolution.

**Pattern 2 — Nested conditional exports miss `types`:**
```json
{ "exports": { ".": { "import": { "types": "./src/index.d.mts", "default": "./dist/index.mjs" } } } }
```
`source_entry_point()` calls `resolve_exports_types_only()` → `resolve_types_condition()`,
which only checks for `"types"` at the **current** nesting level. It does not descend into
`"import"` or `"require"` branches. So the above resolves `source_entry` to `None`, falling
back to `main_entry` (dist).

Note: the general `resolve_to_string()` (used for subpath exports) **does** handle nesting
because `CONDITION_PRIORITY` includes `"types"` and it recurses. The bug is specific to
`resolve_types_condition()`.

**Pattern 3 — Subpath exports resolving to dist:**
```
@trpc/server/adapters/fetch → packages/server/dist/adapters/fetch.mjs
```
Subpath exports use `resolve_export()` → `resolve_to_string()`, which already prefers
`"types"` via `CONDITION_PRIORITY`. But when a subpath export has no `"types"` condition:
```json
{ "exports": { "./adapters/fetch": "./dist/adapters/fetch.mjs" } }
```
the resolved path points to dist. There is no subpath equivalent of `source_entry_point()`
to prefer source files.

**Pattern 4 — Limited source probing candidates:**
`probe_source_entry()` only checks `src/index.ts` and `src/index.tsx`. Packages with
`lib/index.ts`, `index.ts` at root, or other layouts fall through to `main_entry`.

---

## Root cause analysis

### Gap 1: Path normalization in `resolve_workspace_package()`

`typescript.rs:42`:
```rust
Some(e) => pkg.path.join(e),  // e = "./src/index.ts" → non-canonical path
```
Fix: strip `./` prefix before joining (same as subpath resolution already does).

### Gap 2: `resolve_types_condition()` doesn't recurse into condition branches

`types.rs:238-243`:
```rust
fn resolve_types_condition(field: &ExportsField) -> Option<&str> {
    match field {
        ExportsField::Map(map) => map.get("types").and_then(|entry| resolve_to_string(entry)),
        // ↑ Only checks "types" key — misses { "import": { "types": "..." } }
    }
}
```
Fix: after checking `"types"`, also check `"import"` and `"require"` branches for
nested `"types"` conditions.

### Gap 3: No source-preference for subpath exports

`resolve_workspace_subpath()` reads `package.json` and calls `resolve_export()` which
uses the general `resolve_to_string()`. This already prefers `"types"` condition, but for
plain string subpath exports (`"./adapters/fetch": "./dist/adapters/fetch.mjs"`), there
is no mechanism to prefer source. A source-aware subpath resolver should:
1. Try `resolve_export()` with types-only conditions first
2. Fall back to general `resolve_export()`
3. Apply JS→TS remapping on the resolved dist path

### Gap 4: Limited source probing candidates

`workspace_util.rs:22-29` only probes `src/index.ts` and `src/index.tsx`. Adding `lib/`
and root `index.ts` covers more workspace packages.

---

## Desired outcome

```bash
# Re-run oracle to establish true baseline after brief 09 fixes
cargo xtask check-repo \
  --url https://github.com/trpc/trpc \
  --changed-file packages/server/src/index.ts
# → 0 extra edges from dist artifacts

cargo xtask check-repo \
  --url https://github.com/remix-run/react-router \
  --changed-file packages/react-router/lib/types/route-data.ts
# → 0 extra edges from dist artifacts
```

All workspace package imports (root and subpath) resolve to canonicalized source paths.

---

## Architecture

### Path normalization (`crates/resolver/src/typescript.rs`)

Strip `./` prefix from entry values in `resolve_workspace_package()`:

```rust
Some(e) => {
    let clean = e.strip_prefix("./").unwrap_or(e);
    pkg.path.join(clean)
}
```

### Nested types condition (`crates/resolver/src/types.rs`)

Update `resolve_types_condition()` to descend into `"import"` and `"require"` branches:

```rust
fn resolve_types_condition(field: &ExportsField) -> Option<&str> {
    match field {
        ExportsField::String(_) => None,
        ExportsField::Map(map) => {
            // 1. Direct "types" condition
            if let Some(entry) = map.get("types") {
                if let Some(s) = resolve_to_string(entry) {
                    return Some(s);
                }
            }
            // 2. Nested: "import" → { "types": ... }
            for condition in &["import", "require", "default"] {
                if let Some(entry) = map.get(*condition) {
                    if let Some(s) = resolve_types_condition(entry) {
                        return Some(s);
                    }
                }
            }
            None
        }
        ExportsField::Array(arr) => arr.iter().find_map(|e| resolve_types_condition(e)),
    }
}
```

### Source-aware subpath resolution (`crates/resolver/src/types.rs`)

Add a `resolve_export_types_only()` method to `PackageJson` for subpath types-only lookup:

```rust
pub fn resolve_export_types_only(&self, subpath: &str) -> Option<String> {
    self.exports
        .as_ref()
        .and_then(|e| resolve_exports_types_only(e, subpath))
        .map(String::from)
}
```

Then in `resolve_workspace_subpath()`, try types-only first:

```rust
if let Ok(pkg_json) = PackageJson::from_path(&pkg_json_path) {
    let exports_key = format!("./{subpath}");
    // Prefer types-only export (source)
    let exported = pkg_json.resolve_export_types_only(&exports_key)
        .or_else(|| pkg_json.resolve_export(&exports_key));
    if let Some(exported) = exported {
        let target = pkg.path.join(exported.trim_start_matches("./"));
        if let Some(path) = probe_extensions(&target) { ... }
    }
}
```

### Broader source probing (`crates/resolver/src/workspace_util.rs`)

```rust
fn probe_source_entry(pkg_dir: &Path) -> Option<String> {
    for candidate in &[
        "src/index.ts", "src/index.tsx",
        "lib/index.ts", "lib/index.tsx",
        "index.ts", "index.tsx",
    ] {
        if pkg_dir.join(candidate).is_file() {
            return Some(candidate.to_string());
        }
    }
    None
}
```

### Source entry existence verification (`crates/resolver/src/typescript.rs`)

After resolving `source_entry`, verify the file exists before returning:

```rust
pub fn resolve_workspace_package(specifier: &str, topology: &WorkspaceTopology) -> Option<PathBuf> {
    let pkg = topology.find_by_name(specifier)?;

    // Try source_entry first, verify existence.
    if let Some(entry) = &pkg.source_entry {
        let clean = entry.strip_prefix("./").unwrap_or(entry);
        let path = pkg.path.join(clean);
        if path.is_file() {
            return Some(path);
        }
    }

    // Fall back to main_entry.
    if let Some(entry) = &pkg.main_entry {
        let clean = entry.strip_prefix("./").unwrap_or(entry);
        return Some(pkg.path.join(clean));
    }

    Some(pkg.path.clone())
}
```

---

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/resolver/src/typescript.rs` | update | Normalize entry point paths, add existence check, source-aware subpath resolution |
| `crates/resolver/src/types.rs` | update | Fix nested types condition, add `resolve_export_types_only` |
| `crates/resolver/src/workspace_util.rs` | update | Broaden source probing candidates |
| `crates/resolver/tests/source_entry_tests.rs` | update | Add tests for nested types, path normalization |
| `crates/resolver/tests/workspace_protocol_tests.rs` | update | Add tests for normalized paths, existence fallback |
| `docs/reports/2026-03-29-oracle-post-09.md` | create | Baseline oracle report after brief 09 fixes |

---

## Task breakdown

### DAR-000 — Re-run oracle to establish post-brief-09 baseline

**Deliverable:** New oracle report at `docs/reports/2026-03-29-oracle-post-09.md` showing
the true extra-edge count after brief 09 and 10 fixes already on `main`.

**Test filter:** N/A (oracle run, not unit tests)
**Context files:** `crates/xtask/src/check_repo.rs`, `docs/reports/2026-03-29-oracle.md`

**Smart criteria:**
- Report generated against trpc, react-router, and radix-ui
- Extra edge counts documented per repo
- Report identifies which extra edges remain vs which were already fixed by brief 09/10

---

### DAR-001 — Normalize entry point paths in `resolve_workspace_package`

**Deliverable:** Strip `./` prefix from `source_entry` and `main_entry` before joining with
`pkg.path`. Verify source entry exists before returning, with fallback to `main_entry`.

**Test filter:** `workspace_protocol`
**Context files:** `crates/resolver/src/typescript.rs`, this brief

**Smart criteria:**
- `source_entry: Some("./src/index.ts")` resolves to `<pkg>/src/index.ts` (no `./`)
- `main_entry: Some("./dist/index.cjs")` resolves to `<pkg>/dist/index.cjs` (no `./`)
- Non-existent `source_entry` path falls back to `main_entry`
- Non-existent `source_entry` AND `main_entry` falls back to package directory
- Entries without `./` prefix are unaffected
- All existing workspace protocol tests pass

---

### DAR-002 — Fix nested conditional exports in `resolve_types_condition`

**Deliverable:** `resolve_types_condition()` descends into `"import"`, `"require"`, and
`"default"` branches to find nested `"types"` conditions.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- `{ ".": { "import": { "types": "./src/index.d.mts" } } }` → `source_entry_point()` returns `"./src/index.d.mts"`
- `{ ".": { "require": { "types": "./src/index.d.cts" } } }` → returns `"./src/index.d.cts"`
- Top-level `"types"` condition still takes priority over nested
- Non-nested exports (current behavior) are unaffected
- `resolve_to_string()` behavior is unchanged (already handles nesting)

---

### DAR-003 — Source-aware subpath export resolution

**Deliverable:** `resolve_workspace_subpath()` tries types-only subpath export lookup before
falling back to general export resolution. New `resolve_export_types_only()` method on
`PackageJson`.

**Test filter:** `workspace_subpath`
**Context files:** `crates/resolver/src/typescript.rs`, `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- Subpath with `{ "./adapters/fetch": { "types": "./src/adapters/fetch.ts", "import": "./dist/adapters/fetch.mjs" } }` resolves to source
- Subpath with plain string export (`"./adapters/fetch": "./dist/adapters/fetch.mjs"`) resolves to dist (no types alternative)
- Subpath with nested types `{ "./utils": { "import": { "types": "./src/utils.d.ts" } } }` resolves to source
- Filesystem fallback still works when no exports match
- All existing subpath tests pass

---

### DAR-004 — Broaden source probing candidates

**Deliverable:** `probe_source_entry()` checks `lib/index.ts`, `lib/index.tsx`, `index.ts`,
`index.tsx` in addition to the existing `src/index.ts` and `src/index.tsx`.

**Test filter:** `source_entry`
**Context files:** `crates/resolver/src/workspace_util.rs`, this brief

**Smart criteria:**
- Package with `lib/index.ts` but no `src/index.ts` gets `source_entry: Some("lib/index.ts")`
- Package with `index.ts` at root gets `source_entry: Some("index.ts")`
- `src/index.ts` still takes priority over `lib/index.ts` and `index.ts`
- Package with no conventional source file gets `source_entry: None`

---

## Verification

```bash
# 1. Unit tests
cargo xtask verify --filter workspace_protocol
cargo xtask verify --filter source_entry
cargo xtask verify --filter workspace_subpath

# 2. Full pipeline
cargo xtask verify

# 3. Oracle comparison (post-plan)
cargo xtask check-repo \
  --url https://github.com/radix-ui/primitives \
  --changed-file packages/core/number/src/number.ts \
  --min-packages 30 --max-parse-errors 10
# → 0 extra edges from dist artifacts
```

---

## Risks and edge cases

1. **Source entry existence check adds per-import `is_file()` call.** Only fires for
   workspace bare specifiers (not relative imports or subpaths), so the cost is bounded
   by the number of distinct workspace packages — typically < 100.

2. **Broader source probing may match config files.** `index.ts` at the package root could
   be a test runner or config. Mitigation: this only fires after `types`/`typings`/
   `exports["types"]` all fail, and conventional `index.ts` at root is the standard entry
   point pattern.

3. **Nested condition recursion depth.** The implementation recurses through `"import"` →
   `"types"` → string, which is at most 3 levels. Real-world `exports` fields rarely exceed
   2 levels of nesting.

4. **Stale oracle data.** The 2026-03-29 report predates brief 09/10 fixes. DAR-000 re-runs
   the oracle to establish the true baseline before implementing fixes.

5. **Subpath types-only lookup returns `.d.ts` instead of `.ts`.** This is acceptable —
   `.d.ts` files are source artifacts that participate in the import graph and match the
   oracle's behavior.

---

## Out of scope

- **Wildcard subpath exports** (e.g., `"./*": "./src/*.ts"`) — requires pattern matching,
  tracked separately
- **`tsconfig` `paths` resolution** — separate from workspace resolution
- **Non-workspace bare imports** (e.g., `react`, `next`) — correctly classified as external
- **Removing `main_entry` from `WorkspacePackage`** — remains as fallback
