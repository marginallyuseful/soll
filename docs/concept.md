# FileScope — Concept & Constraints

## Concept (high-level)
FileScope is a static-first tooling layer that builds a file-level import graph for TypeScript/TSX projects and uses that graph to scope developer workflows (tests, lint, builds, previews, analysis). It prefers precise symbol-resolution where possible and falls back to file-level scoping when static resolution is ambiguous or impossible. The system is fast (Rust binary), embeddable in CI, and designed for zero-config adoption from a starter template.

## Core value proposition
- Reduce CI and developer feedback latency by running only the minimal set of tasks that are provably affected by a change.
- Deliver deterministic, explainable scoping decisions (why these tests/run steps were chosen).
- Provide a single, reusable import graph artifact that multiple tools can consume (test runners, bundlers, linters, security scanners, AI assistants).

## What the tool produces
- A canonical import graph at file granularity (file → imports, file → imported_by).
- A best-effort symbol index when static resolution allows (exports and statically-referenced imports).
- Per-file content hashes and cached subgraph hashes for change-pruning.
- A concise "affected set" for a given diff/commit: affected files, affected tests, affected entry points.
- Explainable diagnostics showing when and why the system fell back from symbol-level to file-level scoping.

## Key constraints and design decisions
- Git-repo assumption: FileScope assumes it always runs inside a git repository. All file paths throughout the system (graph nodes, cache keys, diagnostic locations, CLI output, napi API) are expressed relative to the git root. This makes graphs and caches portable across machines and worktrees — the same cache is valid regardless of where the repo is checked out. Absolute paths never appear in persisted data or user-facing output.
- Plug-and-play file discovery: FileScope discovers its own source files and changed files by default — users should never have to pass file lists for the common case. In CI (clean checkout), discovery uses `git ls-files` to find all tracked files. Locally, it additionally includes dirty (modified/staged) and untracked files so the graph reflects the developer's working tree. Changed-file detection uses `git diff` against a configurable base ref. Explicit file lists and changed-file overrides are supported as opt-out escape hatches, not the default path. Discovery must be sub-second even for large monorepos (50k+ files) since it is a precondition for all downstream analysis.
- Static-first only: parsing and resolution are entirely static; no runtime tracing is required for core functionality.
- Parser choice: tree-sitter for TS/TSX to get fast, reliable ASTs; semantic gaps are expected and handled by conservative fallbacks.
- Resolver requirement: implement TypeScript-like module resolution (extensions order, index files, package.json exports, tsconfig paths/baseUrl, project references) separate from the parser.
- Conservative safety: never produce false negatives; when symbol resolution is ambiguous, expand to file-level (not whole-package) affected sets.
- No typechecker dependency in the fast path: tsc/tsserver may be used optionally for extra precision (CI/paid tier), but core scoping must not require heavy semantic services.
- Performance-first: graph build and affected calculation must be fast enough for local dev loops and CI (~ms–low-seconds for typical repos).
- Cache-oriented: persist graph and hashes, rebuild only when relevant files/configs change.
- Transparency: always produce an explainable rationale for scoping decisions and fallbacks.
- Minimal onboarding friction: starter template wires file-scoped commands into common CI workflows; local use is free and fully functional.
- Security/privacy: all code analysis is local; any remote license/validation checks must not send repo source code (only license metadata, repo identifier).
- Graph must be a DAG: circular dependency chains are forbidden. Cycles are detected and reported as hard errors.

## Workspace & monorepo support
- Supports both single-package repos and monorepos with workspaces out of the box.
- Parses root and nested `package.json` files to discover workspace topology.
- Understands and resolves `workspace:*` / `workspace:^` / `workspace:~` protocols to local packages.
- Cross-package imports are resolved through the workspace graph, not just filesystem heuristics.
- Multiple tsconfig files across packages are supported (tsconfig paths, baseUrl, composite projects, project references).

## Module resolution
- Implements TypeScript-compatible module resolution: extension probing order, index files, `package.json` `main`/`exports`, tsconfig `paths`/`baseUrl`, project references.
- `package.json` `exports` field: supports conditional exports, subpath patterns, and `import`/`require`/`default` conditions. Must closely match TypeScript's `moduleResolution: bundler` behavior.
- Wildcard re-exports (`export * from './utils'`): resolved by recursively parsing the target module's exports and enumerating each named export. This is the correct, granular path — not a fallback.
- Non-TypeScript imports (CSS modules, JSON, images, `.graphql` files, etc.): tracked at file-level granularity as nodes in the graph. No symbol resolution for these, but changes correctly propagate to all importers.

## Entry points
- Default entry points derived from `package.json` `main` and `exports` fields.
- Adapters/presets can override entry point discovery for framework conventions (e.g., a Next.js adapter knows `app/` and `pages/` directories are entry points).

## Test discovery
- Test file identification is not a core concern — it lives in tool-specific adapters.
- Each adapter (vitest, jest, etc.) reads the respective tool's config to determine test file patterns (`include`/`exclude`/`testMatch`), following the same semantics as the tool itself.

## Adapter / plugin system
- Integration with developer tools happens through dedicated adapters: plugins/extensions/presets for vitest, jest, eslint, and others.
- Adapters are the public integration surface. They are responsible for:
  - Test discovery (reading tool-specific config for test file patterns).
  - Entry point overrides (framework-specific conventions).
  - Translating the affected set into tool-specific invocations.
- The core Rust binary provides the graph, affected set, and resolution logic. Adapters consume this output and wire it into specific tools.

## Graph storage & caching
- Graph and hash data persisted in an embedded key-value store (SQLite or redb) for fast incremental updates.
- Simple `key → value` interface: content-hash-based keys, serialized graph/hash data as values.
- Cache invalidation is content-hash-based: files are re-parsed only when their content hash changes.
- Single-file storage — portable, no external dependencies, supports concurrent reads.

## Fallback / ambiguity cases (will expand to file-level)
- Dynamic imports with non-literal specifiers (e.g., `import(x)` where x is computed at runtime).
- Computed export names or runtime-generated exports (e.g., `exports[computedName] = ...`).
- Unresolved module paths (symlink weirdness, unusual `package.exports` patterns) that cannot be resolved by the static resolver.
- Type vs value namespace ambiguities where static-only analysis cannot determine runtime impact.
- Generated files and codegen artifacts when their provenance cannot be statically determined.

## Guarantees & non-goals
- Guarantee: No false negatives — if the system cannot be sure a test is safe to skip, it will include it (file-level fallback).
- Guarantee: Full transitive closure — affected set walks the entire dependency chain with no depth cutoff.
- Non-goal: Full Bazel-level hermeticity, remote execution, or action replay in the core static product. Those are platform extensions beyond the static-first scope.
- Non-goal: Replacing the TypeScript compiler's semantic model in the fast path. Semantic enrichment is optional and separate.

## Distribution
- Closed-source Rust binary, distributed as prebuilt platform binaries (macOS arm64/x64, Linux arm64/x64 musl/glibc, Windows x64).
- Adapter/plugin packages (npm) are the public integration surface for developer tools.

## Outputs to consumers (examples)
- `filescope graph` → JSON with file nodes, imports, imported_by, exports where resolvable (discovers files automatically)
- `filescope affected --base=main` → JSON with affected files, tests, entry points (discovers files and computes changes automatically)
- `filescope affected --base=main --explain` → includes fallback rationale showing why each file is in the affected set
- `filescope affected --files src/a.ts src/b.ts` → explicit file list override (opt-out from automatic discovery)
- `filescope affected --changed src/a.ts` → explicit changed-file override (opt-out from automatic change detection)
- `filescope inspect <file>` → JSON with imports, exports, and dependents for a single file
- `filescope diagnostics` → JSON listing all fallbacks, ambiguities, and parse errors

All CLI commands output structured JSON by default (`--format=json`). The CLI's JSON output is the canonical machine API — CI scripts, AI agents, and editor integrations consume it directly. No separate API server.

## Error modes & UX
- Graceful conservative fallback: ambiguous cases produce a transparent note and expand to file-level.
- Cycle detection: circular dependencies are reported as hard errors with the full cycle path.
- Diagnostics mode: list ambiguous patterns and suggestions for making code more statically analyzable (e.g., avoid dynamic imports, prefer explicit exports).
- Verbose explainability: provide minimal diffs and trace paths showing how changed file → affected test was derived.

## Risk areas to monitor
- Tree-sitter grammar drift vs latest TypeScript features — require a small maintenance cadence to update grammar and tests.
- Correctness of module resolution (`package.exports`, tsconfig paths) — must match tsc behavior closely to avoid surprises.
- Performance on large monorepos — need caching, incremental updates, and efficient graph serialization.
- Developer trust — transparency and conservative defaults are essential to avoid surprise CI skips.
- `package.json` `exports` complexity — conditional exports and subpath patterns are a correctness minefield; needs thorough test coverage.

## High-level success metrics (signals of market fit)
- % reduction in CI minutes per repo after adopting the tool.
- % of PRs where affected set is smaller than package-level alternatives (Nx/Turbo).
- Number of repos that wire the tool into CI with minimal config.
- Developer adoption: local installs and usage frequency (free local model helps).
- Time to first meaningful saving (how quickly teams see runtime/test savings after adding the tool).

---

## Resolved decisions
- **Adapter distribution:** Separate npm packages per tool (`@filescope/vitest`, `@filescope/jest`, `@filescope/eslint`, etc.) to keep dependency trees clean.
- **Binary invocation from adapters:** Node binding via napi-rs for in-process calls. Avoids serialization overhead and process spawn cost.
- **Workspace cycles:** Hard error, same policy as file-level cycles. Circular workspace dependencies are reported with the full cycle path.
- **Non-TS file symbol tracking:** File-level only. Symbol-level tracking is limited to TypeScript/TSX files. Non-TS imports (CSS, JSON, images, etc.) are graph nodes but not symbol-resolved.
- **Binary distribution:** Standalone installer (not npm postinstall).
- **Minimum supported syntax:** ESM-only for v1. CommonJS (`require()`, `module.exports`) is out of scope.
