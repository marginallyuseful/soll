# Brief: Cloudflare Workers Test Selection

## Problem Statement

Cloudflare Workers tested via Miniflare or `@cloudflare/vitest-pool-workers` have a structural gap: no static import from test file to worker source code. The test calls `worker.dispatchFetch(url)` (Miniflare) or `exports.default.fetch(url)` (Vitest pool), which are in-process API calls. The import graph between `test/worker.test.ts` and `src/routes/orders.ts` is empty.

Without additional information, soll can't determine which tests are affected by a change to worker source files.

## Key Insight: soll's Import Graph Already Knows the Answer

Workers produce a single-chunk bundle. The bundler's transitive closure from the entry point — which is exactly what the sourcemap `sources[]` array contains — is the same set of files soll computes via its import graph from the same entry point.

The entry point lives in `wrangler.toml` (the `main` field). If soll can discover the entry point and connect it to the test file, the existing import graph computes the full transitive closure. No build step. No sourcemap parsing. No runtime instrumentation. Pure static analysis on source files.

### Build-controlling files

The wrangler config itself controls the build — changes to `compatibility_date`, `compatibility_flags`, bindings, or `main` affect worker behavior. The config file is a node in soll's graph with an edge from every test that targets that worker. If `wrangler.toml` changes, all worker tests are selected.

Dependency version changes (lockfile edits) are handled by soll's existing lockfile diffing. When a dependency used by the worker changes version, soll detects it through the lockfile → package edge → import graph path.

The esbuild-oracle (GitHub issue #49) validates this equivalence against real build output.

## Design: Fully Static, Explicit Connections

Three mechanisms connect tests to worker source, each using the connection that the test pattern naturally provides:

### Mechanism A: `cloudflare:workers` Specifier Reducer

For tests using `@cloudflare/vitest-pool-workers`:

```typescript
// test/worker.test.ts
import { env, createExecutionContext } from "cloudflare:test";
import { SELF } from "cloudflare:workers";
```

The `cloudflare:workers` specifier is a virtual module injected at runtime by the Vitest pool. It resolves to whichever entry point is configured in `wrangler.toml`. A `WranglerConfig` specifier reducer rewrites it to the source entry point, and soll's import graph resolves the transitive closure from there.

### Mechanism B: `MiniflareWorkerRef` Fact Collector

Miniflare explicitly does NOT read wrangler config — all bindings are specified via constructor options, and the constructor has no config path option (`wranglerConfigPath` does not exist). The build step (typically `wrangler build -c <config>`) and Miniflare are fully decoupled.

The connection is established via two extraction strategies (tried in order):

**B1: Inline build command extraction** (automatic)

```typescript
before(() => {
  spawnSync("npx wrangler build -c wrangler-build.json", { shell: true });
});
const mf = new Miniflare({ scriptPath: "dist/index.js" });
```

The fact collector scans string literals in the test file for `wrangler build` invocations and extracts the `-c` / `--config` flag value. This is the custom builds pattern from the Cloudflare docs. Only explicit, static strings are matched — no shell parsing, no variable interpolation. The extracted config path is resolved relative to the test file.

| Pattern | Extracted config |
|---|---|
| `"wrangler build -c wrangler-build.json"` | `wrangler-build.json` |
| `"npx wrangler build --config ./wrangler.toml"` | `./wrangler.toml` |
| `"wrangler build"` (no -c flag) | `wrangler.toml` (wrangler's default) |
| Template literal or variable | Not extracted — falls through to B2 |

**B2: `@soll-wrangler-config` comment directive** (explicit fallback)

```typescript
// @soll-wrangler-config wrangler.toml
const mf = new Miniflare({
  scriptPath: "dist/index.js",
  modules: true,
});
```

When no inline build command is found (or the build happens externally), the user declares the connection via a `@soll-wrangler-config <path>` comment directive. The directive must be a leading comment directly before the `new Miniflare(...)` constructor call, or above the `scriptPath` key in the options object. The path is resolved relative to the test file.

Both strategies provide the wrangler config path → `main` field → soll import graph. No build artifacts needed. No sourcemaps. No staleness concern.

### Mechanism C: Direct Import (Zero Configuration)

For tests using the Vitest pool's direct import pattern:

```typescript
// test/worker.test.ts
import worker from "../src/index";
```

This already works. soll's import graph resolves the full transitive closure natively. No new code needed.

## Architecture

```
STATIC ANALYSIS (all mechanisms)
==================================

  1. Wrangler config discovery (WranglerConfigCollector)
  -------------------------------------------------------
  Glob: **/wrangler.toml, **/wrangler.jsonc
        |
        v
  Parse TOML → extract fields:
    - `main` → source entry point (e.g. "src/index.ts")
    - `name` → worker name (for multi-worker disambiguation)
    - `[[services]]` → service binding targets (for cross-worker edges)
  Store as "wrangler_config" annotation on the config file node

  2a. cloudflare:workers / cloudflare:test (SpecifierReducer)
  ---------------------------------------------------------------
  Test file imports "cloudflare:workers" or "cloudflare:test"
        |
        v
  WranglerConfig specifier reducer:
    Detects cloudflare:* protocol
    Reads wrangler config path from Vitest config annotation
      (cloudflareTest({ wrangler: { configPath: "./wrangler.toml" } }))
    Rewrites cloudflare:workers → source entry point (wrangler main field)
        |
        v
  soll import graph resolves full transitive closure
  test/worker.test.ts → wrangler.toml → src/index.ts → src/routes/orders.ts → src/lib/db.ts
  (wrangler.toml is in the edge chain — changes to it propagate to the test)

  2b. new Miniflare({ ... }) (FactCollector + GraphReducer)
  -------------------------------------------------------------------
  Test file contains `new Miniflare({ scriptPath: "dist/index.js" })`
  with either an inline `wrangler build -c <config>` command
  or a `// @soll-wrangler-config <config>` directive
        |
        v
  MiniflareWorkerRef fact collector:
    Detects `new Miniflare(...)` call (confirms this is a worker test)
    Strategy 1: scan string literals for `wrangler build` → extract -c flag
    Strategy 2: scan leading comment before constructor for `@soll-wrangler-config <path>`
    If neither found: emit MINIFLARE_NO_CONFIG diagnostic
        |
        v
  MiniflareWorkerRef graph reducer:
    For each worker ref with a wrangler config path:
      Read wrangler config → `main` field → source entry point
      Create edge: test file → wrangler.toml → source entry point
        |
        v
  soll import graph resolves full transitive closure

  2c. Direct import (existing — no new code)
  ---------------------------------------------------------------
  Test file: import worker from "../src/index"
        |
        v
  soll import graph handles natively


SELECTION
===========

  Changed files (auto-detected from git)
      |
      v
  Standard soll affected-set computation:
    For each test file T:
      If T has edge → entry point → transitive closure containing changed file
      → T is selected
      |
      v
  Selected tests
```

### Why each path has an explicit connection (no directory walking)

Every mechanism resolves through an explicit, declared reference — never by searching the filesystem:

| Pattern | Connection | Authority |
|---|---|---|
| `cloudflare:workers` | Vitest config declares `configPath` → wrangler.toml → `main` field | Vitest pool config |
| Miniflare | Inline `wrangler build -c <config>` command or `@soll-wrangler-config` directive → wrangler.toml → `main` field | Build command string or comment directive |
| Direct import | Import statement → soll resolver | Source code |

No heuristic directory walking. Each path uses the same authority that the runtime itself uses.

## Component Design

### 1. WranglerConfigCollector (Fact Collector)

Extracts configuration from `wrangler.toml` / `wrangler.jsonc` files.

**Crate**: `crates/facts/src/custom/wrangler_config.rs`

**Pattern**: Follows `BunConfigCollector` — matches TOML data files via `data_file_filter`, parses to typed struct, stores as annotation.

```rust
/// Wrangler configuration relevant to soll's graph construction.
///
/// Only captures the fields needed to resolve worker entry points,
/// virtual module specifiers, and cross-worker service bindings.
/// Runtime-only options (vars, compatibility flags, etc.) are
/// intentionally omitted.
pub struct WranglerConfig {
    /// Worker entry point source file.
    /// Corresponds to the `main` field in wrangler.toml.
    pub main: Option<String>,

    /// Worker name, used for multi-worker disambiguation
    /// and service binding target resolution.
    pub name: Option<String>,

    /// Service binding targets — other workers this worker calls internally.
    /// Extracted from `[[services]]` entries in wrangler.toml.
    /// Each entry names a worker whose source should be included in the
    /// test's transitive closure.
    pub services: Vec<ServiceBinding>,
}

/// A service binding declaration from wrangler.toml.
///
/// Represents a `[[services]]` entry that creates a cross-worker
/// dependency: this worker can call the target worker at runtime.
pub struct ServiceBinding {
    /// The binding variable name (e.g., "AUTH").
    pub binding: String,
    /// The target worker's name (matches `name` in another wrangler.toml).
    pub service: String,
}
```

| Aspect | Detail |
|---|---|
| File filter | None (no JS/TS config files to parse) |
| Data file filter | `**/wrangler.toml`, `**/wrangler.jsonc` |
| Annotation key | `"wrangler_config"` |
| Parse (TOML) | TOML → `serde_json::Value` → extract `main`, `name`, and `[[services]]` |
| Parse (JSONC) | Strip comments → JSON → `serde_json::Value` → extract same fields |

**JSONC parsing**: `wrangler.jsonc` uses JSON with `//` and `/* */` comments. A small comment-stripping pass before `serde_json::from_str` is sufficient — no full JSONC parser needed. The strip pass handles: single-line comments (`//`), block comments (`/* */`), and trailing commas (common in JSONC). This is a utility function in `crates/core/` reusable by any future JSONC data file.

### 2. WranglerConfig Specifier Reducer

Resolves `cloudflare:workers` and `cloudflare:test` virtual module specifiers to the worker's source entry point.

**Crate**: `crates/graph/src/reducer/builtins/wrangler_config.rs`

**Pattern**: Follows `JestConfigReducer` / `VitestConfigReducer` — reads annotations from facts map, creates edges.

However, this is a `SpecifierReducer` (not a `GraphReducer`), because it rewrites a specifier before the pipeline resolves it. This matches how the brief describes it: "detects imports of `cloudflare:workers`, rewrites to the worker entry point file."

```rust
/// Resolves `cloudflare:workers` and `cloudflare:test` specifiers to the
/// worker entry point declared in `wrangler.toml`.
///
/// This is structurally identical to how `TsconfigPathsReducer` rewrites
/// aliased specifiers using `tsconfig.json` — a config file determines the
/// resolution target.
#[derive(Debug)]
pub struct WranglerConfigReducer {
    /// Resolved entry point path (git-root-relative).
    /// Populated from the `wrangler_config` annotation's `main` field.
    entry_point: Option<PathBuf>,
}

impl SpecifierReducer for WranglerConfigReducer {
    fn name(&self) -> &str { "WranglerConfig" }

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution {
        // Only handle cloudflare:* protocol specifiers
        if !specifier.starts_with("cloudflare:") {
            return SpecifierResolution::Skip;
        }
        // Rewrite to entry point, let downstream reducers resolve the file
        match &self.entry_point {
            Some(entry) => /* resolve entry relative to wrangler config dir */,
            None => /* emit WRANGLER_CONFIG_MISSING diagnostic, return Skip */,
        }
    }
}
```

**Specifiers handled:**

| Specifier | Rewrite target | Notes |
|---|---|---|
| `cloudflare:workers` | `main` from wrangler.toml | Primary worker entry |
| `cloudflare:test` | External (no rewrite) | Test utilities, no source mapping needed |
| `cloudflare:sockets`, `cloudflare:email`, etc. | External | Runtime APIs, not project files |

### 3. MiniflareWorkerRef Fact Collector

Extracts the build output path from `new Miniflare({...})` constructor calls in test files.

**Crate**: `crates/facts/src/custom/miniflare_worker_ref.rs`

**Pattern**: Follows `JestMockCollector` — matches JS/TS test files via `file_filter`, walks AST to find constructor calls, extracts string literal arguments.

```rust
/// A reference from a test file to a Miniflare worker's wrangler config.
///
/// Extracted from inline `wrangler build -c <config>` commands or
/// `// @soll-wrangler-config <path>` comment directives.
pub struct MiniflareWorkerRef {
    /// Path to the wrangler config file (relative to the test file).
    /// Extracted from build command `-c` flag or `@soll-wrangler-config` directive.
    /// `None` when neither is found.
    pub wrangler_config_path: Option<String>,
    /// Worker name if provided (from `name` property in the workers array).
    /// Used for multi-worker disambiguation.
    pub name: Option<String>,
    /// Source span for diagnostic reporting.
    pub span: Span,
}
```

| Aspect | Detail |
|---|---|
| File filter | `**/*.test.{ts,js,mts,mjs}`, `**/*.spec.{ts,js,mts,mjs}`, `**/test/**/*.{ts,js,mts,mjs}`, `**/tests/**/*.{ts,js,mts,mjs}` |
| AST pattern | `NewExpression` where callee is `Miniflare` |
| Extraction — strategy 1 | Scan string literals in the file for `wrangler build` → extract `-c` / `--config` flag value. No flag → default `wrangler.toml`. Only static strings (no template literals or variables). |
| Extraction — strategy 2 | Scan leading comment directly before `new Miniflare(...)` or above `scriptPath` key for `@soll-wrangler-config <path>` directive |
| Extraction — `workers` array | Each worker in the array is a separate `MiniflareWorkerRef`. Config path applies to all workers in the same test file. |
| No config found | Emit `MINIFLARE_NO_CONFIG` diagnostic |
| Annotation key | `"miniflare_worker_refs"` (array — a test may reference multiple workers) |

### 4. MiniflareWorkerRef Graph Reducer

Creates edges from test files with `MiniflareWorkerRef` annotations to the corresponding worker source entry point.

**Crate**: `crates/graph/src/reducer/builtins/miniflare_worker_ref.rs`

**Pattern**: Follows `JestConfigReducer` — reads annotations from facts map, resolves references, creates edges.

```rust
/// GraphReducer that wires Miniflare test files to worker source entry points
/// via wrangler config.
///
/// For each test file with `"miniflare_worker_refs"` annotations:
/// 1. Reads the wrangler config path (from constructor option or directive)
/// 2. Reads the `main` field → source entry point
/// 3. Creates edges: test file → wrangler.toml → source entry point
/// 4. Resolves service bindings → edges to bound workers' entry points
///
/// The edges use `EdgeKind::Import` so soll's standard transitive
/// closure includes the full worker dependency tree.
#[derive(Debug)]
pub struct MiniflareWorkerRefReducer;
```

**Resolution logic:**

1. For each `MiniflareWorkerRef`, resolve the wrangler config path relative to the test file
2. Read the `"wrangler_config"` annotation from that file's facts
3. Extract `main` → source entry point, resolve relative to wrangler config directory
4. Create edges: test → wrangler.toml → entry point
5. For each `service` in the config's `services` array: resolve the named worker (see Service Binding Resolution below)

No build artifacts, no sourcemaps. The wrangler config is the single source of truth.

**Multi-worker tests:**

A test file may construct multiple Miniflare instances or use the `workers` array option. The fact collector extracts ALL worker references. The graph reducer resolves each against the nearest wrangler config. In monorepos where different workers have different configs, each test resolves to the config nearest to it.

**Dynamic scriptPath:**

When `scriptPath` is not a string literal, the fact collector stores `None` and emits `MINIFLARE_DYNAMIC_PATH`. The graph reducer creates no edge. The test file falls through to conservative selection via the plugin's fallback behavior: when any file in the worker's transitive closure changes and a test has `MINIFLARE_DYNAMIC_PATH`, the test is selected.

### 5. Cloudflare Plugin

Registers the collectors and reducers. Activated by auto-detection or explicit config.

**Crate**: `crates/plugin/src/builtins/cloudflare.rs`

**Pattern**: Follows `JestPlugin`, `VitestPlugin` — implements the plugin trait, registers collectors and reducers.

**Auto-detection**: Checks for `miniflare`, `@cloudflare/vitest-pool-workers`, or `wrangler` in `package.json` devDependencies.

**No explicit config needed.** The wrangler config is always discoverable by walking up directories from the test file (or from the file importing `cloudflare:*`), just like tsconfig discovery. No `[cloudflare]` section in `soll.toml` required.

## Diagnostics

| Code | Level | When | Consequence |
|---|---|---|---|
| `MINIFLARE_NO_CONFIG` | Warning | Miniflare constructor found but no `wranglerConfigPath` option and no `@soll-wrangler-config` directive | Cannot determine wrangler config. Test conservatively selected. |
| `WRANGLER_CONFIG_MISSING` | Warning | `cloudflare:workers` import detected but Vitest config has no `configPath`, or the referenced config doesn't exist | Specifier stays unresolved. Test conservatively selected. |
| `WRANGLER_MAIN_MISSING` | Warning | wrangler config found but no `main` field | Cannot determine entry point. Test conservatively selected. |
| `WRANGLER_ENTRY_UNRESOLVED` | Error | `main` field in wrangler config points to a file that doesn't exist in the git index | Configuration error — entry point path is wrong. |

## Selection Granularity

| Level | Mechanism | When a source file changes... |
|---|---|---|
| **Per-worker** (default) | Import graph transitive closure from entry point | All tests connected to that worker's entry point are selected |
| **Per-import** (Vitest pool direct import) | Standard soll import graph | Finest granularity — only tests whose transitive closure includes the changed file |

Per-worker and per-import produce the same result for single-worker projects (the common case). They differ only in multi-worker projects where a test targets a specific worker.

Per-route refinement (selecting only tests whose matched routes are affected) is out of scope for this brief. It requires the route plugin architecture described in the parent brief (`playwright-test-selection.md` Layer 4) and is a cross-cutting concern that benefits both Workers and Playwright.

## Configuration

**Zero config.** The Cloudflare plugin activates automatically when `miniflare`, `@cloudflare/vitest-pool-workers`, or `wrangler` is detected in `package.json` devDependencies. Each test pattern uses its own explicit connection (Vitest config `configPath`, Miniflare `scriptPath` + sourcemap, or direct import). No `soll.toml` section needed.

## Multi-worker Projects

In a multi-worker monorepo, each worker has its own `wrangler.toml` and source entry point. Tests in different directories target different workers.

- The `WranglerConfigCollector` discovers ALL `wrangler.toml` files in the project
- The `WranglerConfigReducer` resolves `cloudflare:workers` via the Vitest config's explicit `configPath`
- The `MiniflareWorkerRefReducer` resolves each ref via inline build command or `@soll-wrangler-config` directive
- This handles the common monorepo pattern: `packages/worker-a/wrangler.toml` + `packages/worker-a/test/`

### Service Binding Resolution

When worker A has a service binding to worker B (`[[services]]` in wrangler.toml), a test exercising worker A implicitly depends on worker B's source. Changes to B's code could cause A's service binding calls to fail. soll must track these cross-worker edges.

**How it works:**

1. `WranglerConfigCollector` extracts `[[services]]` entries from every `wrangler.toml`. Each entry has a `service` field naming the target worker.

2. The `MiniflareWorkerRefReducer` (and `WranglerConfigReducer`) build a **worker name index**: a map from worker `name` → wrangler config file, constructed from all discovered `"wrangler_config"` annotations.

3. When processing a test's worker:
   - Read the worker's `services` array from its wrangler config
   - For each `ServiceBinding { service: "auth-worker" }`:
     - Look up `"auth-worker"` in the worker name index
     - Find the target wrangler config → read its `main` field → target entry point
     - Create edges: test → target wrangler.toml → target entry point
   - soll's import graph computes the transitive closure from each target entry point

4. This is **transitive**: if worker B has a service binding to worker C, the test gets edges to C's entry point too. The reducer follows service binding chains up to a configurable depth (default: 5, to prevent cycles in misconfigured setups).

**Example:**

```
# packages/api/wrangler.toml
name = "api-worker"
main = "src/index.ts"
[[services]]
binding = "AUTH"
service = "auth-worker"

# packages/auth/wrangler.toml
name = "auth-worker"
main = "src/index.ts"
```

```typescript
// packages/api/test/api.test.ts
const mf = new Miniflare({ scriptPath: "dist/index.js" });
```

Graph edges created:
```
test/api.test.ts
  → packages/api/wrangler.toml       (config edge — config changes select test)
    → packages/api/src/index.ts       (entry point)
      → packages/api/src/routes/...   (transitive deps)
  → packages/auth/wrangler.toml      (service binding edge)
    → packages/auth/src/index.ts      (bound worker entry point)
      → packages/auth/src/lib/...     (transitive deps)
```

If `packages/auth/src/lib/jwt.ts` changes → `test/api.test.ts` is selected because it transitively depends on the auth worker via service binding.

**Miniflare `workers` array:**

The Miniflare constructor also supports multi-worker setups directly:

```typescript
const mf = new Miniflare({
  workers: [
    { name: "main", scriptPath: "dist/main/index.js", modules: true },
    { name: "auth", scriptPath: "dist/auth/index.js", modules: true },
  ],
});
```

The `MiniflareWorkerRefCollector` extracts ALL entries from the `workers` array. Each is a separate `MiniflareWorkerRef`. The graph reducer creates edges to each worker's entry point (via nearest wrangler config or the worker name index). No service binding resolution needed here — the test explicitly declares all its workers.

### Diagnostics for multi-worker

| Code | Level | When |
|---|---|---|
| `WRANGLER_SERVICE_TARGET_MISSING` | Warning | `[[services]]` names a worker not found in any discovered wrangler config |
| `WRANGLER_SERVICE_CYCLE` | Warning | Service binding chain exceeds max depth (possible cycle) |

## Verification

| Scenario | Expected behavior |
|---|---|
| Source file change (via cloudflare:workers) | Change `src/lib/db.ts` → test importing `cloudflare:workers` is selected via entry point transitive closure |
| Source file change (via Miniflare) | Change `src/lib/db.ts` → test constructing Miniflare with that worker is selected |
| Source file change (direct import) | Change `src/lib/db.ts` → `soll affected` includes test via import graph (works today) |
| Test file itself changed | Always selected (standard soll behavior) |
| New test file | Not in graph → always selected |
| `cloudflare:workers` pattern | Resolved via WranglerConfig reducer → entry point → transitive closure |
| `cloudflare:test` pattern | Resolved as external (test utilities, not worker source) |
| Miniflare without config | `MINIFLARE_NO_CONFIG` diagnostic → test conservatively selected |
| Missing wrangler config | `WRANGLER_CONFIG_MISSING` diagnostic → specifier unresolved, conservative selection |
| Missing `main` field | `WRANGLER_MAIN_MISSING` diagnostic → no entry point, conservative selection |
| Entry point doesn't exist | `WRANGLER_ENTRY_UNRESOLVED` error → config is wrong |
| Multi-worker (separate wrangler configs) | Each test resolves to nearest wrangler config's entry point |
| Service binding (A → B) | Test targeting worker A also includes worker B's transitive closure via `[[services]]` |
| Transitive service binding (A → B → C) | Test targeting A includes B and C's closures |
| Service binding target missing | `WRANGLER_SERVICE_TARGET_MISSING` diagnostic → bound worker not tracked, test still selected for primary worker changes |
| Miniflare `workers` array | All workers in array get edges to their entry points |
| wrangler.toml changed | Test selected — config file is in the edge chain |
| Worker entry point renamed | soll reads current wrangler config on every run — self-heals |

## Relationship to Parent Brief

This brief is extracted from `playwright-test-selection.md` Layer 2c. Key differences from the parent:

| Aspect | Parent brief (Layer 2c) | This brief |
|---|---|---|
| Primary mechanism | Sourcemap `sources[]` from build output | soll import graph from source entry point |
| Build step required | Yes (`wrangler deploy --dry-run --outdir dist`) | No |
| Sourcemap parsing | Required | Not used — explicit config paths instead (esbuild-oracle #49 verifies equivalence) |
| Runtime instrumentation | None | None |
| New infrastructure | Sourcemap parser, build management, staleness detection | Fact collector, specifier reducer, graph reducer (existing patterns) |
| Config surface | `[workers]` with `build`, `outdir`, `wrangler_config` | Zero config — auto-detected from `package.json` + `wrangler.toml` |

The simplification is possible because Workers produce a single-chunk bundle — the bundler's transitive closure equals soll's import graph transitive closure. For Playwright (multi-chunk, code-splitting), sourcemap parsing IS required because chunk boundaries are a bundler decision invisible to static analysis.

## File Manifest

### Rust: Fact collectors

| Action | Path | Description |
|---|---|---|
| Create | `crates/facts/src/custom/wrangler_config.rs` | WranglerConfigCollector: extract `main` and `name` from wrangler.toml / wrangler.jsonc |
| Create | `crates/facts/src/custom/miniflare_worker_ref.rs` | MiniflareWorkerRefCollector: extract `scriptPath` / `modules[].path` from `new Miniflare({...})` |
| Modify | `crates/facts/src/custom/mod.rs` | Register new collectors |
| Modify | `crates/facts/src/custom/registry.rs` | Add collectors to `with_defaults()` |

### Rust: Specifier reducer

| Action | Path | Description |
|---|---|---|
| Create | `crates/graph/src/reducer/builtins/wrangler_config.rs` | WranglerConfigReducer: rewrite `cloudflare:*` specifiers → source entry point |
| Modify | `crates/graph/src/reducer/builtins/mod.rs` | Register new reducer |

### Rust: Graph reducer

| Action | Path | Description |
|---|---|---|
| Create | `crates/graph/src/reducer/builtins/miniflare_worker_ref.rs` | MiniflareWorkerRefReducer: create edges from Miniflare test files → worker entry point |
| Modify | `crates/graph/src/reducer/builtins/mod.rs` | Register new reducer |

### Rust: Plugin

| Action | Path | Description |
|---|---|---|
| Create | `crates/plugin/src/builtins/cloudflare.rs` | CloudflarePlugin: auto-detection, collector/reducer registration |
| Modify | `crates/plugin/src/builtins/mod.rs` | Register new plugin |

### Rust: JSONC utility

| Action | Path | Description |
|---|---|---|
| Create | `crates/core/src/jsonc.rs` | Strip `//`, `/* */` comments and trailing commas from JSONC strings before JSON parsing |
| Modify | `crates/core/src/lib.rs` | Export `jsonc` module |

### Rust: Diagnostics

| Action | Path | Description |
|---|---|---|
| Modify | `crates/core/src/error.rs` (or equivalent) | Add `MINIFLARE_NO_CONFIG`, `WRANGLER_CONFIG_MISSING`, `WRANGLER_MAIN_MISSING`, `WRANGLER_ENTRY_UNRESOLVED`, `WRANGLER_SERVICE_TARGET_MISSING`, `WRANGLER_SERVICE_CYCLE` error codes |

## Completed Spikes

| Spike | Key finding | Impact on this brief |
|---|---|---|
| Miniflare sourcemaps (Spike 10) | Sourcemaps produced by default, `sources[]` has all TS files | Validates esbuild-oracle approach (#49); sourcemaps NOT used for selection |
| dispatchFetch interception (Spike 11) | Instance wrapper works, prototype patch fails | NOT used — static-only design eliminates need for runtime interception |
| Vitest pool import graph (Spike 12) | Direct import works natively, `cloudflare:workers` is opaque | Confirms WranglerConfig reducer is needed; direct import is zero-config |

## Out of Scope

| Feature | Rationale | Where addressed |
|---|---|---|
| Sourcemap-based source set | soll import graph + explicit config paths provide equivalent for single-chunk Workers | esbuild-oracle (#49) for verification |
| Build artifact management | No build step needed | Eliminated by design |
| Runtime interception (dispatchFetch) | Static-only design | Not needed |
| Route-level refinement | Requires route plugin architecture (itty-router, Hono) | Parent brief Layer 4 |
| Wrangler Pages projects | Different entry point model | Future brief |
