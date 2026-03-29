# Feature Brief 09 — npm/Yarn/Bun Workspace Discovery

## Problem

The oracle comparison report (2026-03-29) identifies **Issue D**: `PnpmWorkspaceDiscovery` is the only implementation of the `WorkspaceDiscovery` trait. It reads `pnpm-workspace.yaml` exclusively — repos that define workspaces via `package.json#workspaces` (npm, Yarn, Bun) return 0 packages and lose all cross-package resolution.

shadcn-ui is the concrete example: it uses npm workspaces, so discovery returns an empty topology. The test suite currently works around this with `min_packages: 0`, masking the gap.

### How `package.json` workspaces work

npm, Yarn, and Bun all read a `"workspaces"` field from the root `package.json`:

```json
{
  "workspaces": ["packages/*", "apps/*"]
}
```

Yarn also supports an object form:

```json
{
  "workspaces": {
    "packages": ["packages/*", "apps/*"]
  }
}
```

The semantics are identical to pnpm's `packages` globs: each pattern expands to directories containing a `package.json`.

### Impact

- shadcn-ui: blocked (0 workspace packages → no cross-package edges)
- Any npm/Yarn/Bun monorepo: same problem
- `concept.md` states "Parses root and nested `package.json` files to discover workspace topology" — the current implementation does not fulfill this for non-pnpm repos

## Desired outcome

```bash
# shadcn-ui discovers workspace packages and resolves cross-package imports
cargo nextest run -p integration-tests --run-ignored=all -E 'test(shadcn_ui)'
# → min_packages >= 1, cross-package resolution edges present
```

## Architecture

### New struct: `PackageJsonWorkspaceDiscovery` (`crates/resolver/src/package_json_discovery.rs`)

Implements `WorkspaceDiscovery`. Reads the root `package.json`, extracts the `"workspaces"` field (supporting both the array form and Yarn's object form), expands globs, and reads each matching `package.json` — identical to how `PnpmWorkspaceDiscovery` processes its patterns.

```rust
pub struct PackageJsonWorkspaceDiscovery;

impl WorkspaceDiscovery for PackageJsonWorkspaceDiscovery {
    fn discover(&self, root: &Path) -> Result<WorkspaceTopology, DiagnosticBag> {
        let pkg_json_path = root.join("package.json");
        let pkg: serde_json::Value = /* read and parse */;
        let patterns = extract_workspace_patterns(&pkg)?;
        // Same glob expansion + package.json reading as PnpmWorkspaceDiscovery
    }
}
```

Pattern extraction logic:

```rust
fn extract_workspace_patterns(root_pkg: &serde_json::Value) -> Option<Vec<String>> {
    match root_pkg.get("workspaces")? {
        // Array form: ["packages/*", "apps/*"]
        Value::Array(arr) => Some(arr.iter().filter_map(|v| v.as_str().map(String::from)).collect()),
        // Yarn object form: { "packages": ["packages/*"] }
        Value::Object(obj) => obj.get("packages")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(String::from)).collect()),
        _ => None,
    }
}
```

### Composite discovery (`crates/resolver/src/composite_discovery.rs`)

A `CompositeWorkspaceDiscovery` tries multiple strategies in priority order, returning the first non-empty result:

1. `pnpm-workspace.yaml` exists → `PnpmWorkspaceDiscovery`
2. Root `package.json` has `"workspaces"` → `PackageJsonWorkspaceDiscovery`
3. Neither → empty topology (single-package repo)

```rust
pub struct CompositeWorkspaceDiscovery;

impl WorkspaceDiscovery for CompositeWorkspaceDiscovery {
    fn discover(&self, root: &Path) -> Result<WorkspaceTopology, DiagnosticBag> {
        // Try pnpm first (pnpm repos may also have package.json workspaces)
        if root.join("pnpm-workspace.yaml").exists() {
            return PnpmWorkspaceDiscovery::new().discover(root);
        }
        // Fall back to package.json workspaces
        PackageJsonWorkspaceDiscovery::new().discover(root)
    }
}
```

### Integration test update

`suite.rs:discover_workspace` switches from `PnpmWorkspaceDiscovery` to `CompositeWorkspaceDiscovery`. The shadcn-ui test spec is updated to require `min_packages >= 1` and adds a sampled resolution edge.

### Shared glob expansion

Both `PnpmWorkspaceDiscovery` and `PackageJsonWorkspaceDiscovery` perform the same glob expansion + `package.json` reading. Extract this into a shared helper:

```rust
// crates/resolver/src/workspace_util.rs
pub fn expand_workspace_globs(
    root: &Path,
    patterns: &[String],
) -> Result<Vec<WorkspacePackage>, DiagnosticBag>
```

This deduplicates the glob-walk + `PackageJson::from_path` + `WorkspacePackage` construction logic currently in `PnpmWorkspaceDiscovery::discover` (lines 75–104).

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/resolver/src/workspace_util.rs` | create | Shared `expand_workspace_globs` helper |
| `crates/resolver/src/pnpm_discovery.rs` | update | Delegate glob expansion to `workspace_util` |
| `crates/resolver/src/package_json_discovery.rs` | create | `PackageJsonWorkspaceDiscovery` — reads `package.json#workspaces` |
| `crates/resolver/src/composite_discovery.rs` | create | `CompositeWorkspaceDiscovery` — tries pnpm then package.json |
| `crates/resolver/src/lib.rs` | update | Export new modules |
| `crates/integration-tests/src/suite.rs` | update | Use `CompositeWorkspaceDiscovery` |
| `crates/integration-tests/tests/oss_repos.rs` | update | shadcn-ui `min_packages >= 1` |

## Task breakdown

### WSD-001 — Extract shared glob expansion helper

**Deliverable:** `crates/resolver/src/workspace_util.rs` with `expand_workspace_globs` function. `PnpmWorkspaceDiscovery` refactored to use it.

**Test filter:** `pnpm`
**Context files:** `crates/resolver/src/pnpm_discovery.rs`, `crates/resolver/src/types.rs`, this brief

**Smart criteria:**
- `expand_workspace_globs(root, patterns)` returns `Vec<WorkspacePackage>` from glob patterns
- `PnpmWorkspaceDiscovery` delegates to this helper (no duplicated glob logic)
- All existing pnpm discovery tests pass unchanged
- Function is `pub` and documented

---

### WSD-002 — Implement `PackageJsonWorkspaceDiscovery`

**Deliverable:** `crates/resolver/src/package_json_discovery.rs` implementing `WorkspaceDiscovery`.

**Test filter:** `package_json_discovery`
**Context files:** `crates/resolver/src/workspace_util.rs`, `crates/core/src/workspace.rs`, this brief

**Smart criteria:**
- Reads `package.json` from `root` and extracts `"workspaces"` patterns
- Supports array form (`["packages/*"]`) and Yarn object form (`{ "packages": [...] }`)
- Returns `WorkspaceDiscoveryFailed` diagnostic when `package.json` is missing or has no `workspaces` field
- Uses `expand_workspace_globs` for pattern expansion
- Unit tests cover: array form, object form, missing field, missing file

---

### WSD-003 — Implement `CompositeWorkspaceDiscovery`

**Deliverable:** `crates/resolver/src/composite_discovery.rs` implementing `WorkspaceDiscovery`.

**Test filter:** `composite_discovery`
**Context files:** `crates/resolver/src/pnpm_discovery.rs`, `crates/resolver/src/package_json_discovery.rs`, `crates/core/src/workspace.rs`, this brief

**Smart criteria:**
- Tries `PnpmWorkspaceDiscovery` when `pnpm-workspace.yaml` exists
- Falls back to `PackageJsonWorkspaceDiscovery` otherwise
- Returns empty topology when neither strategy finds packages
- Unit tests cover: pnpm-only dir, npm-only dir, both present (pnpm wins), neither present

---

### WSD-004 — Wire composite discovery into integration tests

**Deliverable:** `suite.rs` uses `CompositeWorkspaceDiscovery`. shadcn-ui spec updated.

**Test filter:** `shadcn_ui`
**Context files:** `crates/integration-tests/src/suite.rs`, `crates/integration-tests/tests/oss_repos.rs`, this brief

**Smart criteria:**
- `discover_workspace` uses `CompositeWorkspaceDiscovery` instead of `PnpmWorkspaceDiscovery`
- shadcn-ui test spec has `min_packages >= 1`
- shadcn-ui integration test passes (workspace packages discovered)
- All other OSS integration tests still pass (no regressions)

## Verification

```bash
# 1. Existing tests pass (no regressions from refactor)
cargo xtask verify

# 2. New unit tests pass
cargo xtask verify --filter "package_json_discovery|composite_discovery"

# 3. shadcn-ui integration test discovers packages
cargo nextest run -p integration-tests --run-ignored=all -E 'test(shadcn_ui)'
# → min_packages >= 1, non-empty topology

# 4. All OSS integration tests still pass
cargo nextest run -p integration-tests --run-ignored=all
```

## Out of scope

- Issue A (relative import resolution) — separate brief
- Issue B (workspace packages resolving to dist artifacts) — separate brief
- Bun-specific `bunfig.toml` workspace config (Bun reads `package.json#workspaces`, same as npm)
- Yarn Berry PnP resolution (`.pnp.cjs`) — only workspace discovery via `package.json` is in scope
- Automatic package manager detection beyond file presence checks
