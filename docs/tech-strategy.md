# Soll — Tech Strategy

## Architecture overview

```mermaid
graph TD
    subgraph Adapters ["Adapters (npm packages)"]
        vitest["@soll/vitest"]
        jest["@soll/jest"]
        other["@soll/..."]
    end

    vitest & jest & other -->|napi-rs in-process| napi

    subgraph Core ["Core (Rust)"]
        napi["napi / cli"]

        napi --> discovery

        discovery["Discovery\n(git ls-files / status / watcher)"]
        discovery -->|"SourceSnapshot { files, changed }"| facts

        facts["Facts\n(tree-sitter parsing per file)"]
        facts -->|"FileFact { path, hash, parsed }"| factsmap

        factsmap["FactsMap\n(HashMap&lt;FileId, FileFact&gt;)"]
        factsmap --> pipeline

        subgraph pipeline ["Reducer Pipeline"]
            direction TB
            base["BaseGraphBuilder\n(nodes from FactsMap, no edges)"]
            base --> spec
            spec["Specifier Reducers\n(ExtensionProbe, Workspace)"]
            spec -->|"resolve imports → edges"| graphr
            graphr["Graph Reducers\n(structural transforms)"]
            graphr --> enrich
            enrich["Enrichment Reducers\n(TestClassifier, ContentHash)"]
        end

        pipeline -->|"ImportGraph\n(nodes + edges + metadata)"| graph

        graph["Graph Engine\n(DAG, affected-set, hashing)"]
        graph <--> store["Store\n(KV cache)"]
    end
```

The system splits into two layers:

1. **Core (Rust binary)** — discovery, fact extraction, reducer pipeline, graph construction, affected-set computation, caching.
2. **Adapters (npm packages)** — tool-specific integration that consumes core output via napi-rs bindings.

### Supported languages

Soll supports multiple source languages. Rust is a first-class target alongside TypeScript — the project dogfoods on its own Cargo workspace. The parser and resolver are language-aware; the graph engine, store, CLI, and napi layers are language-agnostic.

| Language | Parser grammar | Resolver | Workspace discovery |
|----------|---------------|----------|-------------------|
| TypeScript / TSX | tree-sitter-typescript | TS `bundler` resolution | `package.json` workspaces (npm/yarn/pnpm) |
| Rust | tree-sitter-rust | Cargo module resolution | `Cargo.toml` `[workspace]` members |

---

## Core — Rust binary

### Discovery (source files & change detection)

Automatic file discovery is the default entry point for all Soll operations. Users should not need to pass file lists — Soll finds its own inputs from git.

**Design:** Discovery is a separate component from fact collection (parsing). It answers "which files exist?" and "which files changed?", producing a `SourceSnapshot` that feeds into the parsing pipeline. This separation enables swappable backends without touching the analysis pipeline.

**`SourceDiscovery` trait:**
```rust
pub trait SourceDiscovery {
    fn discover(&self, root: &Path, options: &DiscoveryOptions) -> Result<SourceSnapshot, DiscoveryError>;
}
```

**Implementations:**

| Backend | Mode | Source | Use case |
|---------|------|--------|----------|
| `GitSourceDiscovery` | `GitTracked` | `git ls-files` | CI (clean checkout) |
| `GitSourceDiscovery` | `GitAll` | `git ls-files` + `git status` (dirty + untracked) | Local development |
| `GitSourceDiscovery` | `Auto` | CI env detection → `GitTracked` or `GitAll` | Default — just works |
| `ExplicitSources` | `Explicit` | User-provided `Vec<PathBuf>` | Override / opt-out |
| `WatcherDiscovery` | — | Watchman / inotify / FSEvents | Future: incremental |

**Performance target:** Sub-second for 50k+ files. `git ls-files` is already fast (reads the index, no disk stat). Untracked file detection (`--others --exclude-standard`) adds a stat pass but is bounded by the working tree, not repo history.

**Change detection:** When a `base_ref` is provided (e.g., `"main"`), discovery computes `git diff --name-only <base>...HEAD` to produce the changed-file set. This replaces the need for callers to run their own git diff and pass `--changed`.

**Override semantics:** When users provide an explicit file list (via `--files` in CLI, or `include` in the NAPI binding), discovery is skipped entirely. The explicit list is used as-is. This is the escape hatch for unusual setups (generated file lists, non-git repos, custom filters).

**Crate:** `crates/discovery/` — depends only on `core`. Does not depend on `parser`, `resolver`, `graph`, or `facts`.

### Parser (tree-sitter)
Uses tree-sitter with per-language grammars. The parser is language-aware: it selects the grammar based on file extension and produces a uniform import/export representation consumed by the resolver and graph engine.

**TypeScript / TSX:**
- Uses tree-sitter with the TypeScript/TSX grammar.
- Extracts from each file:
  - Import statements: named imports, default imports, namespace imports, side-effect imports.
  - Export statements: named exports, default exports, re-exports, wildcard re-exports.
  - Dynamic imports with literal specifiers (non-literal specifiers trigger file-level fallback).
- ESM-only for v1. `require()` / `module.exports` are ignored.
- Non-TS file imports (CSS, JSON, images, `.graphql`) are recorded as file-level edges — no symbol extraction.

**Tree-sitter grammar maintenance (TypeScript):**

The upstream `tree-sitter/tree-sitter-typescript` grammar may lag behind TypeScript's syntax evolution. Soll uses an **optimistic patching** strategy with a **git submodule** to stay current:

**Submodule location:** `vendor/tree-sitter-typescript/` (tracks `marionebl/tree-sitter-typescript:master`).

`crates/parser/Cargo.toml` depends on the submodule via a path dependency:
```toml
tree-sitter-typescript = { path = "../../vendor/tree-sitter-typescript" }
```

**Strategy:**

1. **Fork:** `marionebl/tree-sitter-typescript` carries patches for newer TS syntax (e.g. `satisfies`, `using`/`await using`, `const` type parameters, variance modifiers).
2. **Consume:** The fork is vendored as a git submodule at `vendor/tree-sitter-typescript/`, consumed via Cargo path dependency. This gives instant rebuild on local edits — no git fetch or registry round-trip.
3. **Contribute upstream:** Each patch is submitted as a PR to `tree-sitter/tree-sitter-typescript`. The fork rebases on upstream regularly.
4. **Converge:** When upstream merges a fix, the fork drops the patch. Once all patches land upstream, the dependency can move back to crates.io.

**Local iteration workflow:**

1. Edit grammar files in `vendor/tree-sitter-typescript/` (e.g. `typescript/grammar.js`).
2. Regenerate the parser: `cd vendor/tree-sitter-typescript && tree-sitter generate`.
3. Build and test soll: `cargo run -p xtask -- verify`.
4. Changes in the submodule show up as a dirty submodule in `git status`.

**Upstream PR workflow:**

1. `cd vendor/tree-sitter-typescript && git checkout -b fix/my-syntax-fix`.
2. Make changes, commit, push to the fork.
3. File a PR against `tree-sitter/tree-sitter-typescript`.
4. Back in soll root: `git add vendor/tree-sitter-typescript && git commit` to pin the new submodule commit.

**CI setup:**

Run `git submodule update --init --recursive` before any build step. This ensures the submodule is checked out at the pinned commit.

**When a new TypeScript syntax construct causes parse errors:**

- Identify the failing construct from integration test diagnostics.
- Patch the grammar in `vendor/tree-sitter-typescript/` (add/modify grammar rules, regenerate `src/parser.c`).
- Add a parser edge-case test in `crates/parser/tests/edge_case_tests.rs` to prevent regression.
- Open an upstream PR with the same fix.

**Rust:**
- Uses tree-sitter with the Rust grammar.
- Extracts from each file:
  - `use` declarations: `use crate::`, `use super::`, `use self::`, `use <extern_crate>::`, grouped imports (`use foo::{bar, baz}`).
  - `mod` declarations: `mod foo;` (file-based module) and inline `mod foo { ... }` (ignored for graph edges — contained in parent).
  - `pub use` re-exports: treated the same as wildcard re-exports in TS — the re-exported symbols are resolved by following the target module.
  - `extern crate` declarations (rare in edition 2021+, but supported).
- Macro-generated imports (`include!`, proc-macro-generated `use` statements) are not statically resolvable — file-level fallback with diagnostic.
- `#[cfg(test)]` modules and `#[test]` functions are tagged for test discovery.

### Resolver
Per-language module resolution. Each language backend implements the same trait — given a specifier and origin file, produce a resolved file path (or error with source location).

**TypeScript resolver** (`moduleResolution: bundler` semantics):

- **Extension probing:** `.ts`, `.tsx`, `.d.ts`, `.js`, `.jsx`, `/index.ts`, `/index.tsx`, etc.
- **`package.json` `exports`:** Conditional exports (`import`/`require`/`default`), subpath patterns. Must match TypeScript `bundler` resolution behavior.
- **`package.json` `main`:** Fallback when `exports` is absent.
- **tsconfig `paths` / `baseUrl`:** Path alias resolution.
- **tsconfig project references:** Cross-project resolution for composite builds.
- **Workspace resolution:** `workspace:*` / `workspace:^` / `workspace:~` protocols resolved to local packages via workspace topology.

TypeScript workspace topology is discovered by parsing root and nested `package.json` files, supporting npm/yarn/pnpm workspace configs.

**Rust resolver** (Cargo/edition 2021 module semantics):

- **`mod` declarations:** `mod foo;` resolves to `foo.rs` or `foo/mod.rs` relative to the declaring file's directory. Edition 2018+ path semantics (no `mod.rs` required for nested modules, but `mod.rs` is supported).
- **`use` paths:** `crate::` resolves from the crate root (`lib.rs` or `main.rs`). `super::` resolves to the parent module. `self::` resolves within the current module.
- **External crates:** `use <crate_name>::` resolves to the dependency's `lib.rs` via `Cargo.toml` `[dependencies]`. Crate renames (`package = "..."` or `[dependencies.alias]`) are respected.
- **Cargo workspace topology:** Discovered by parsing the root `Cargo.toml` `[workspace]` members/exclude globs. Path dependencies (`path = "../foo"`) resolve to local crates.
- **`#[path = "..."]` attribute:** Explicit module path overrides are respected.
- **Build script outputs / generated code:** Not statically resolvable — file-level fallback with diagnostic.

### Re-export resolution

**TypeScript — wildcard re-exports:**
`export * from './utils'` is resolved by recursively parsing the target module's exports:
1. Parse target file → enumerate named exports.
2. Each named export is treated as an individually re-exported symbol from the source file.
3. Recursive: if the target itself has `export *`, follow the chain.
4. Cycle detection applies — circular `export *` chains are a hard error.

**Rust — `pub use` re-exports:**
`pub use foo::bar;` and `pub use foo::*;` follow the same recursive resolution strategy:
1. Resolve the target module path.
2. Enumerate its public symbols (items with `pub` visibility).
3. Glob re-exports (`pub use foo::*;`) enumerate all `pub` items from the target.
4. Cycle detection applies.

### Graph engine
- Directed acyclic graph (DAG) of file nodes with import/imported-by edges.
- **All file paths are git-root-relative.** Graph nodes, edge endpoints, and symbol locations use paths relative to the repository root (discovered via `git rev-parse --show-toplevel` or equivalent). No absolute paths are stored in the graph or persisted to the cache. This makes the graph portable across machines and worktrees.
- Language-agnostic: the graph stores resolved file paths and symbol IDs regardless of source language. Mixed-language graphs are supported (e.g., a repo with both Rust and TypeScript).
- Symbol-level edges for TS/TSX and Rust files where static resolution succeeds.
- File-level edges for non-TS/non-Rust files and ambiguous cases.
- **Cycle detection:** Hard error on any circular dependency. Reports the full cycle path.
  - Applies to both file-level and workspace-level dependency cycles.
- **Affected-set computation:** Full transitive closure from changed files. No depth cutoff.
  - Input: set of changed files (from git diff or explicit list).
  - Output: affected files, affected tests (via adapter-provided test file list), affected entry points.
- **Hashing:** Per-file content hashes (SHA-256 or xxHash). Subgraph hashes for efficient cache invalidation.

### Store
- Embedded key-value store for graph persistence and caching.
- Backend: LMDB via [`heed`](https://docs.rs/heed). Chosen for its N-readers + 1-writer concurrent model across processes (shared reader table mmap'd into `lock.mdb`), which is necessary for safely sharing the cache between simultaneous `soll` invocations (CI matrix, watcher alongside CLI, parallel `soll_inspect` tool calls). Pure-Rust alternatives (redb) take a process-exclusive `flock` and force concurrent processes into a cold-rebuild deopt.
- Interface: `key: String → value: Bytes`. Content-hash-based keys.
- **All stored paths are git-root-relative.** Because paths are never absolute, the cache remains valid when the repo is cloned to a different location, checked out in a different worktree, or used in CI with a different workspace prefix.
- Cache invalidation: files are re-parsed only when their content hash changes.
- Incremental updates: only re-process files with changed hashes, then update affected graph edges.

---

## Adapters — npm packages

### Architecture
Each adapter is a separate npm package:
- `@soll/vitest` — vitest plugin
- `@soll/jest` — jest transformer/runner
- `@soll/eslint` — eslint plugin
- `@soll/nextjs` — Next.js adapter (entry point discovery for `app/`, `pages/`)
- Others as needed

Adapters communicate with the Rust core via **napi-rs** (Node-API bindings). This gives:
- In-process calls — no child process spawn overhead.
- Direct memory sharing — no JSON serialization round-trip for large graphs.
- Type-safe Node.js API generated from Rust types.

### Adapter responsibilities
1. **Test discovery:** Read the tool's own config to determine test file patterns.
   - vitest adapter reads `vitest.config.ts` → `include`/`exclude` patterns.
   - jest adapter reads `jest.config.js` → `testMatch`/`testPathIgnorePatterns`.
   - Follows the exact same semantics as the tool itself.
2. **Entry point overrides:** Framework adapters contribute additional entry points beyond `package.json` `main`/`exports`.
   - Next.js: `app/**/page.tsx`, `pages/**/*.tsx`, `app/**/route.ts`, etc.
   - Custom: user config for arbitrary entry point patterns.
3. **Affected-set translation:** Convert the core's affected-set output into tool-specific invocations.
   - vitest: filter test files to only affected ones, pass to vitest's `--testPathPattern` or programmatic API.
   - eslint: scope lint to affected files + their direct dependents.
   - Bundler adapters: trigger rebuild for affected entry points only.

### napi-rs binding surface
The Rust core exposes a minimal API to Node.js. All file path arguments and return values are **git-root-relative** — callers must not pass absolute paths.

```
buildGraph(rootDir: string, options?: GraphOptions): Graph
getAffectedFiles(graph: Graph, changedFiles?: string[]): AffectedSet
getAffectedTests(graph: Graph, changedFiles?: string[], testFiles?: string[]): string[]
getAffectedEntryPoints(graph: Graph, changedFiles?: string[], entryPoints?: string[]): string[]
explainAffected(graph: Graph, changedFiles?: string[], targetFile: string): Explanation
```

**Plug-and-play defaults:** `buildGraph(rootDir)` with no options discovers source files automatically via git. `getAffectedFiles(graph)` with no `changedFiles` computes the changed set from `git diff` against the configured base ref. Explicit file lists override automatic discovery when provided. Options include workspace config overrides, tsconfig path, base ref for change detection, and cache directory. Exact API shape TBD during implementation.

---

## Distribution

### Rust binary
- Closed-source. Distributed as prebuilt platform binaries:
  - macOS: arm64, x64
  - Linux: arm64, x64 (musl and glibc)
  - Windows: x64
- **Standalone installer** (not npm postinstall). Similar model to `rustup` or `proto`:
  - Shell script for macOS/Linux: `curl -fsSL https://soll.dev/install.sh | sh`
  - PowerShell script or MSI for Windows.
  - Installs to a well-known location (e.g., `~/.soll/bin/`), adds to PATH.
  - Version management built in: `soll self-update`.

### napi-rs bindings
- Published as an npm package (`@soll/core` or `@soll/binding`).
- Contains platform-specific native modules (one per OS/arch combo).
- Uses the `optionalDependencies` pattern (like `@esbuild/*`, `@swc/*`) so npm/pnpm/yarn only downloads the binary for the current platform.
- The napi package bundles the same Rust core — the standalone installer and the npm binding produce functionally identical behavior.

### Adapter packages
- Published to npm as standard packages.
- Depend on `@soll/core` (the napi binding) as a peer or direct dependency.
- No native code in adapters — pure TypeScript/JavaScript.

---

## Cargo workspace layout

```
Cargo.toml                  # workspace root
crates/
  discovery/                # source file discovery & change detection (git, watcher)
  parser/                   # tree-sitter parsing, import/export extraction
  resolver/                 # Per-language module resolution (TypeScript + Rust)
  graph/                    # DAG construction, affected-set, hashing
  store/                    # KV store trait + LMDB backend (via heed)
  cli/                      # soll binary, JSON output contract
  core/                     # shared types, error types, string interner
  napi/                     # napi-rs Node.js bindings
  xtask/                    # cargo xtask verify, cargo xtask task
```

Each crate maps to a component from the architecture overview. The `core` crate contains shared types (error structures, interned string IDs, span types) that all other crates depend on.

---

## Build & release pipeline

### Rust core
- Cargo workspace for all crates listed above.
- Cross-compilation via `cross` or `cargo-zigbuild` for all target triples.
- CI produces:
  - Standalone binaries (tar.gz / zip per platform).
  - napi `.node` files per platform.
- Release artifacts uploaded to a CDN (for the installer) and npm (for the binding package).

### Adapter packages
- TypeScript source, compiled to ESM.
- Standard npm publish from CI.
- Versioned independently from the core, but tested against a matrix of core versions.

---

## Performance — zero-copy discipline

Performance is a first-order concern, not an afterthought. The Rust core must be designed for zero-copy data flow wherever possible.

### Principles
- **Memory-mapped file I/O:** Use `mmap` (via `memmap2`) to read source files. The parser and resolver operate on borrowed slices of the mapped region — no copying file contents into owned `String`s.
- **Arena allocation:** Graph nodes, edges, and symbol metadata are allocated in typed arenas (e.g., `bumpalo` or `typed-arena`). This eliminates per-node heap allocations, improves cache locality, and makes bulk deallocation free.
- **String interning:** File paths (always git-root-relative), module specifiers, and symbol names are interned into a global string table. Graph edges and symbol references store interned IDs (u32), not owned strings. Comparisons become integer equality checks.
- **Borrowed AST traversal:** tree-sitter nodes are traversed in-place over the memory-mapped source. Import/export extraction produces interned IDs and byte-range spans — no intermediate AST copies.
- **Parallel file processing:** Use `rayon` for parallel parsing and resolution across files. Each file's parse is independent and operates on its own mmap'd region. The graph merge step is the only synchronization point.
- **Incremental rebuild:** Only re-parse files whose content hash changed. Unchanged files reuse cached graph edges from the KV store. The store itself uses zero-copy reads where the storage backend supports it (LMDB's mmap-backed `get` returns slices into the mapped file).
- **Serialization:** Graph serialization to the KV store uses a compact binary format (e.g., `rkyv` for zero-copy deserialization, or `postcard` for compact size). Avoid JSON for internal persistence.

### Allocation budget
The goal is that steady-state operation (incremental rebuild after small change) performs:
- Zero heap allocations for unchanged files.
- One mmap + one parse + arena allocation per changed file.
- One KV store write per changed file's graph edges.

---

## Path Handling

### Root-relative path convention

All `FileId` values use forward-slash-separated root-relative paths. Never absolute paths.

**Why:** Identity — two references to the same file must produce the same `FileId`. Absolute paths vary by machine; root-relative paths are stable across environments.

### Single derivation point

Root-relative paths are computed once at discovery time and stored in `SourceSnapshot.all_files_relative`. Downstream code (file_set build, facts collection, extension index) must use pre-computed paths instead of re-deriving them from absolute paths.

**Why:** Performance — `normalize_path` + `RootRelativePath::from_absolute` is O(path_depth) per file. With 70K files across multiple consumers, redundant derivation costs hundreds of milliseconds.

### Debug guard

`FileId::debug_assert_relative()` fires in debug/test builds when an absolute path is interned as a FileId. This is zero-cost in release builds. The assertion is checked automatically in `FileId::from_root_relative()` and `BaseGraphBuilder::build()`.

---

## Error handling — source-located diagnostics

Every error the system produces must be traceable to a specific source location. Errors without context are bugs.

### Error structure
All errors carry:
- **File path:** Git-root-relative path to the file where the error originated.
- **Span:** Byte offset range (start, end) into the source file. Converted to line:column for display.
- **Error code:** Machine-readable identifier (e.g., `E001`, `RESOLVE_FAILED`, `CYCLE_DETECTED`).
- **Message:** Human-readable description of what went wrong.
- **Context:** Relevant source snippet (2-3 lines around the error span).
- **Help:** Optional suggestion for how to fix the issue.

### Display format
```
error[CYCLE_DETECTED]: circular dependency detected
  --> src/utils/helpers.ts:12:1
   |
12 | import { format } from '../formatters';
   | ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   |
   = cycle: src/utils/helpers.ts → src/formatters/index.ts → src/utils/helpers.ts
   = help: break the cycle by extracting shared code into a separate module

error[RESOLVE_FAILED]: cannot resolve module specifier
  --> src/components/App.tsx:3:27
   |
 3 | import { theme } from '@ui/tokens';
   |                        ^^^^^^^^^^^^
   |
   = searched: tsconfig paths, workspace packages, node_modules
   = help: check that '@ui/tokens' is listed in tsconfig paths or is a workspace package
```

### Error propagation
- Rust core uses a structured error type (not `anyhow` string errors). All error variants carry file path + span.
- Errors are collected, not fatal — the graph build continues past individual file errors, collecting all diagnostics. A file that fails to parse is treated as "opaque" (file-level fallback, all dependents are affected).
- napi-rs binding surfaces errors as structured JavaScript objects with `file`, `line`, `column`, `code`, `message`, and `help` fields.
- CLI renders errors in the rustc-style format shown above (using `miette` or `ariadne` for pretty-printing).

---

## CLI — first-class interface

The CLI is not a debug afterthought — it is a primary interface for testing, scripting, and agent consumption.

### Design goals
- **Machine-readable by default:** All commands output structured JSON. Human-friendly output is opt-in via `--format=pretty`.
- **Agent-friendly:** JSON output is stable and predictable. Agents (LLMs, CI scripts) can parse it without fragile text scraping. Every command supports `--format=json` (default) and `--format=pretty`.
- **Fast feedback for development:** `soll affected` must return results in milliseconds for incremental cases. The CLI is the primary way to test core logic during development — no Node.js or adapter setup required.
- **Composable:** Output is designed for piping. `soll affected --base=main --format=json | jq '.testFiles[]'` works naturally.

### Commands
```
soll graph [--root <dir>]               Build/update the import graph (discovers files automatically)
soll affected --base <ref> [--head <ref>] Compute affected set (discovers files & changes automatically)
soll affected --files <file,...>          Override: explicit source file list (skip discovery)
soll affected --changed <file,...>        Override: explicit changed file list (skip change detection)
soll affected --base <ref> --explain     Include fallback rationale in affected output
soll inspect <file>                     Show imports, exports, and dependents for a single file
soll diagnostics                        List all fallbacks, ambiguities, and parse errors
soll cache status                       Show cache stats (hit rate, stale entries, size)
soll cache clear                        Clear the graph cache
```

**Discovery defaults:** When `--files` is not provided, Soll discovers source files via git (tracked files in CI, tracked + dirty + untracked locally). When `--changed` is not provided, Soll computes changes via `git diff` against `--base`. Explicit flags override automatic discovery for custom workflows.

### JSON output contract
All commands return a top-level object with:
- `ok: boolean` — whether the command succeeded.
- `data: object` — command-specific result payload.
- `errors: Error[]` — any diagnostics or errors, each with source location fields.
- `timing: { totalMs, parseMs, resolveMs, graphMs }` — performance breakdown for profiling.

This makes the CLI the canonical integration point for any consumer that doesn't need the napi-rs in-process binding — CI scripts, AI agents, editor integrations, or manual debugging.

---

## Key technical risks & mitigations

| Risk | Impact | Mitigation |
|------|--------|------------|
| tree-sitter TS grammar lags behind new syntax | Parse failures, incorrect graph | Pin grammar version, test against TS nightly, maintain patch fork if needed |
| Rust macro-generated imports not statically visible | Missed edges, false negatives | File-level fallback for files using proc macros that generate `use`/`mod` statements. Diagnostic emitted. |
| Rust edition differences in module resolution | Wrong file lookup for `mod` declarations | Support edition 2015 `mod.rs` style and edition 2018+ flat style; detect edition from `Cargo.toml` |
| `package.json` `exports` edge cases | Wrong resolution, false positives | Comprehensive test suite against Node.js resolution behavior, fuzzing against real-world packages |
| napi-rs version skew | Binding crashes on some Node versions | Test against Node 18/20/22 in CI, pin napi-rs version |
| Large monorepo performance | Slow graph build | Incremental parsing, parallel file processing (rayon), efficient KV store |
| Workspace cycle detection false positives | Blocks valid repos | Clear error messages with cycle path, escape hatch flag if needed (but cycles remain unsupported) |

---

## Alternatives considered

### Go instead of Rust (leveraging tsgo)

**Context:** Microsoft is rewriting the TypeScript compiler and typechecker in Go (`tsgo`). Since Soll targets TypeScript as its primary language, Go could potentially allow reuse of tsgo's module resolution and parsing infrastructure.

**Decision:** Rust remains the better choice.

**Rationale:**

1. **Soll doesn't need the typechecker.** The core design is static-first: tree-sitter handles AST parsing, and module resolution is implemented from scratch. tsgo's typechecker solves a problem Soll explicitly scopes out of the fast path.
2. **Module resolution reuse is impractical.** tsgo's resolver is tightly coupled to its internal VFS and program model — it is not designed as a standalone reusable library. Soll would re-implement resolution semantics regardless of language choice.
3. **Node.js interop is stronger in Rust.** napi-rs provides zero-copy, in-process Node.js bindings with type-safe generated APIs. Go's CGO-based Node bindings carry the goroutine scheduler and GC overhead, making them heavier and less ergonomic. Since npm adapter packages are a primary distribution channel, this matters.
4. **tree-sitter has first-class Rust bindings.** Using tree-sitter from Go is possible but less natural and less well-supported.
5. **Zero-copy discipline favors Rust.** The performance strategy (mmap, arena allocation, string interning, borrowed traversal) aligns with Rust's ownership model. Go's GC and value semantics work against these patterns.

**Where Go could help:** If Soll later adds an optional `tsc`/`tsserver` semantic enrichment layer, embedding tsgo as a library would be trivial from Go. This remains a possible future consideration for a precision-mode sidecar, but does not justify switching the core engine.

---

## V1 scope boundary

### In scope
- TypeScript/TSX parsing (ESM only)
- Rust parsing (`use`, `mod`, `pub use`, `extern crate`)
- Full TypeScript module resolution (extensions, `exports`, tsconfig paths, workspace protocols)
- Full Rust module resolution (`mod` declarations, `use` paths, Cargo workspace topology, path dependencies)
- File-level + symbol-level graph for TS and Rust files
- File-level graph for non-TS/non-Rust imports
- Content-hash caching with embedded KV store
- Cycle detection (hard error)
- Affected-set computation (full transitive closure)
- napi-rs Node binding
- Vitest, Jest, and ESLint adapters
- Standalone installer
- CLI: `soll graph`, `soll affected` (with `--explain`), `soll inspect`, `soll diagnostics`, `soll cache`

### Out of scope for v1
- CommonJS support (`require`, `module.exports`)
- CSS module class-name-level symbol tracking
- Runtime tracing / dynamic analysis
- Remote execution or distributed caching
- ESLint adapter (v1, lower priority than vitest/jest)
- IDE extensions
- `tsc`/`tsserver` semantic enrichment layer
- Rust proc-macro expansion (file-level fallback is used instead)
- Rust `build.rs` generated code tracking
- Languages beyond TypeScript and Rust

---

## Known limitations

### JSX in `.js` files

Soll parses `.js` files with the plain JavaScript grammar — **JSX syntax in `.js` files is not supported**. Files like `.storybook/preview.js` that contain JSX (`<Story />`) will produce parse errors (`Expected '>' but found 'Identifier'`).

**Workaround:** Rename `.js` files that use JSX to `.jsx`. This aligns with the standard convention that JSX requires an explicit `.jsx` or `.tsx` extension.

### Code-generator template files

Nx generator template files (e.g. `__className__.tsx`, `__fileName__.stories.tsx`) contain template placeholders like `<%= className %>` that are not valid TypeScript. These files produce `Unexpected token` parse errors and cannot be statically analysed. This is expected — template files are not real source and have no meaningful import edges.
