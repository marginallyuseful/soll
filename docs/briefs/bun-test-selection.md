# Bun Test Selection

Static analysis of bun test configuration and seamless test filtering via preload-based integration.

## Problem

Bun's test runner discovers and executes all test files matching hardcoded patterns (`*.test.*`, `*_test.*`, `*.spec.*`, `*_spec.*`). There is no built-in mechanism to scope test execution to only files affected by a change — no test sequencer API (like Jest), no plugin system for filtering (like Vitest), and no programmatic test runner API.

Projects using `bun test` need the same affected-set scoping that soll provides for Jest and Vitest: only run tests whose transitive dependencies include a changed file.

## Decisions

### 1. Inline TOML parsing, no dedicated crate

Bun's config file (`bunfig.toml`) is flat TOML with a small `[test]` section containing ~5 keys. This is dramatically simpler than Jest configs (JS AST walking, 15 config options, preset chains) or Vitest configs (defineConfig wrapper, nested sections, aliases, workspaces). Parsing is handled inline in the fact collector using the `toml` crate — no dedicated `bun-config` crate needed. If bun later adds JS-based config, we can extract to a crate then.

### 2. Fact collector + graph reducer (mirror architecture)

Same pattern as Jest and Vitest — independent, parallel modules with no shared framework:

- `BunConfigCollector`: fact collector for `bunfig.toml`, produces `"bun_config"` annotation
- `BunMockCollector`: fact collector for `mock.module()` calls, produces `"import_actions"` annotation
- `BunConfigReducer`: graph reducer that wires test→config edges, resolves preloads, applies mock actions

Collectors and reducers are always registered. The collector's file filter restricts to `bunfig.toml`. The reducer is a no-op when no `"bun_config"` annotations exist. Zero cost for non-bun projects.

### 3. Star topology through config file

Test files get an edge to their nearest `bunfig.toml`. The config file gets edges to preload scripts and the external `"bun"` package. A change to a preload script propagates through bunfig.toml to all associated test files.

```
test.spec.ts ──→ bunfig.toml ──→ preload.ts ──→ dependencies
                      │
                      ├──→ .env.test
                      ├──→ .env
                      ▼
                   "bun" pkg
```

### 4. Hardcoded test patterns (matching bun's scanner)

Bun's test file discovery patterns are hardcoded in `Scanner.zig` and not configurable:

- Suffixes: `.test`, `_test`, `.spec`, `_spec`
- Extensions: `.ts`, `.tsx`, `.js`, `.jsx`, `.mjs`, `.cjs`, `.mts`, `.cts`

The reducer replicates these exact patterns to identify test files. `[test].root` scopes discovery to a subdirectory (single directory, resolved relative to bunfig.toml location, defaults to project root). `[test].pathIgnorePatterns` excludes globs within that root (matched via `globset::GlobSet`).

### 5. Preload + Bun.plugin integration (JS adapter)

Bun test has no sequencer or filter API. Integration uses `Bun.plugin`'s `onLoad` hook, registered via a preload script:

```toml
[test]
preload = ["@soll/bun/preload"]
```

The preload registers a plugin that intercepts test file loading. Non-affected test entry points receive `{ contents: "export {}", loader: "js" }` — bun still "discovers" the file but no tests execute. Affected files and non-test dependencies are read, transpiled via `Bun.Transpiler`, and returned with `{ loader: "js" }`.

**Validated:** A spike confirmed that `onLoad` fires for test entry points (not just imports), that returning empty content cleanly skips tests (0 tests run, no errors), and that `Bun.Transpiler` correctly strips TypeScript features. Tested on bun v1.3.9.

**Known bun plugin bugs and why they don't apply:**

| Bug | Why irrelevant |
|-----|---------------|
| #9446 — onLoad not called for non-filesystem paths | Test files are real files on disk |
| #5044 — loader: "ts"/"js" misidentifies module format | We always return `loader: "js"` with pre-transpiled ESM content |
| #5303 — can't return null to fall through | We handle every matched file: affected files get real content, non-affected get empty |

### 6. Test file set guard (preload ordering independence)

The onLoad filter matches all `*.test.*`/`*.spec.*` files, including ones imported as dependencies by other preload scripts. To avoid incorrectly emptying a non-test dependency, the preload obtains the test file set from soll (computed by the BunConfigReducer) and only empties files that are known test entry points AND not in the affected set:

```
if testFiles.has(path) AND NOT affectedFiles.has(path) → empty module
else → read, transpile, pass through
```

This makes preload ordering irrelevant — non-test dependencies always get their real content.

### 7. Mock handling

Bun's `mock.module(specifier, factory)` (from `bun:test`) replaces a module at runtime, severing the real dependency. The `BunMockCollector` detects these calls and produces import actions that remove the corresponding edges.

`mock.restore()` is ignored for static analysis — it's a runtime cleanup call (typically in `afterEach`/`afterAll`), not a declaration of intent. The mock is in effect during test execution.

| Call | Static action |
|------|--------------|
| `mock.module(specifier, factory)` | Remove edge to specifier |
| `mock.restore()` | Ignored |

### 8. Graceful fallback

If soll computation fails (missing git data, napi error, unsupported bun version), the preload logs a warning and lets all files through — no tests are skipped. Same resilience pattern as the Jest sequencer's try/catch.

## Design

### BunConfigCollector (facts crate)

- **File filter:** `**/bunfig.toml` (data file filter — TOML, not a language file)
- **Parsing:** `toml` crate with serde deserialization
- **Output:** `"bun_config"` annotation containing:

```rust
struct BunTestConfig {
    /// Scripts loaded before test files (dependency edges).
    preload: Vec<String>,
    /// Root directory for test discovery (relative to bunfig.toml, defaults to project root).
    root: Option<String>,
    /// Glob patterns excluding files from discovery.
    path_ignore_patterns: Vec<String>,
}
```

### BunMockCollector (facts crate)

- **File filter:** None (runs on all TS/JS files, early exit if no `mock` identifier)
- **Detection:** `mock.module(specifier, factory)` where `mock` is either imported from `"bun:test"` or used as an auto-imported global (bun test injects test globals automatically)
- **Output:** `"import_actions"` map per specifier
- **Languages:** TypeScript, JavaScript, TSX, JSX
- **AST requirement:** FullAst

### BunConfigReducer (graph crate)

Four-step reduction:

1. **Find config nodes** — scan for `"bun_config"` annotations, add bunfig.toml → `"bun"` package edge
2. **Resolve preload scripts** — for each preload entry, resolve to file node or external package edge
3. **Resolve env files** — scan for `.env`, `.env.test`, `.env.test.local` in the config directory. If present, create bunfig.toml → env file edges. Bun test sets `NODE_ENV=test` and auto-loads these files; a change to any of them could affect all tests.
4. **Assign test files** — match files against hardcoded bun patterns, scoped by root and pathIgnorePatterns, create test → bunfig.toml edges
5. **Apply mock actions** — read `"import_actions"`, remove mocked import edges

### JS adapter (packages/bun/)

```
packages/bun/
  src/
    preload.ts      # Bun.plugin registration + onLoad interception
    index.ts         # getAffectedTests() programmatic API
  package.json
  tsconfig.json
```

- **Preload:** registers `Bun.plugin`, computes affected set + test file set via napi, intercepts onLoad
- **API:** `getAffectedTests({ root, changedFiles, tests })` for programmatic use
- **Dependency:** `@marginallyuseful/soll-native` (napi bindings)

### Napi addition

`getTestFiles()` method on `SollInstance` — returns the set of file paths identified as test entry points by the BunConfigReducer. Used by the preload's scoping guard.

## Scope

**In scope:**
- bunfig.toml `[test]` section parsing (preload, root, pathIgnorePatterns)
- Hardcoded bun test pattern matching
- mock.module() edge removal
- Preload-based onLoad integration
- Graceful fallback on error
- `getTestFiles()` napi method

**Out of scope:**
- Dedicated bun-config crate (too simple to warrant)
- Bun workspace support (bun test has no workspace concept)
- Alias support (bunfig.toml has no alias config)
- `test.include` patterns (bun PR #26714 not merged)
- `package.json` embedded test config (bun doesn't support this)

## Pre-existing infrastructure to verify

- **bun.lock parsing** (`crates/lockfile/src/parsers/bun.rs`) — already wired into the lockfile diffing pipeline. Package version changes in `bun.lock` propagate through external package edges. Integration tests should verify that a lockfile-detected update to a preload dependency (e.g., `@happy-dom/global-registrator`) correctly marks all test files as affected via the `bunfig.toml → preload → package` edge chain.

## Assumptions

- Bun's hardcoded test patterns won't change without a major version bump
- `Bun.plugin` onLoad continues to fire for test entry points (validated on v1.3.9)
- `Bun.Transpiler` handles all TypeScript/JSX features used in test files
- napi bindings work in bun's runtime (bun has napi compatibility)
