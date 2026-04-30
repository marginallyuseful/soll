# Soll — Test Strategy

Testing strategy optimized for AI agent (Claude Code) feedback loops, using TDD-guard-enforced red-green-refactor cycles.

---

## 1. Toolchain

| Tool | Role |
|------|------|
| cargo-nextest | Test runner — parallel execution, JSON output, integrates with tdd-guard-rust |
| tdd-guard + tdd-guard-rust | Claude Code hooks enforcing red-green-refactor cycle |
| proptest | Property-based testing for graph invariants, resolver determinism |
| cargo-mutants | Mutation testing — QA gate for the test suite itself |
| cargo clippy | Lint gate (`-D warnings`) |
| cargo fmt | Format gate (`--check`) |
| bacon / watchexec | File watching for manual dev (not used by agents) |

### Setup

**tdd-guard + tdd-guard-rust + cargo-nextest:**

```bash
# Install cargo-nextest
cargo install cargo-nextest --locked

# Install tdd-guard (Claude Code hook)
cargo install tdd-guard-rust --locked

# Configure tdd-guard in .claude/hooks.json (project-level)
# tdd-guard-rust hooks into pre-tool and post-tool events
# to enforce RED → GREEN → REFACTOR cycle
```

**cargo-mutants:**

```bash
cargo install cargo-mutants --locked
```

Configuration in `.cargo/mutants.toml`:

```toml
examine_globs = [
  "crates/xtask/src/task_model.rs",
  "crates/xtask/src/task.rs",
  "crates/xtask/src/plan.rs",
  "crates/xtask/src/verify.rs",
]

exclude_globs = [
  "**/tests/**",
]
```

Equivalence mutations and integration-dependent functions are excluded via `exclude_re` patterns — see `.cargo/mutants.toml` for the full list.

---

## 2. Verification Pipeline

Single unified command:

```bash
cargo xtask verify [--filter <test-filter>]
```

Under the hood, runs sequentially:

1. `cargo fmt --check`
2. `cargo clippy -- -D warnings`
3. `cargo nextest run [-E 'test(<filter>)']`

### Agent TDD loop

```
1. Confirm RED:    cargo xtask verify --filter <target>    → must FAIL
2. Implement
3. Confirm GREEN:  cargo xtask verify --filter <target>    → must PASS
4. Full verify:    cargo xtask verify                      → all tests pass
```

### CI gate

CI runs the full pipeline plus mutation testing:

```bash
cargo xtask verify
cargo mutants --test-tool=nextest
```

---

## 3. Test Layers

### Layer 1 — Unit tests

In-module `#[cfg(test)]` blocks. No I/O, deterministic, fast (<10ms each). Explicit assertions — no snapshot frameworks.

### Layer 2 — Property-based tests (proptest)

Fuzz invariants that must hold for all inputs:

- Graph is always a DAG (no cycles after construction)
- Resolver is deterministic (same input → same output)
- Affected-set is monotonic (adding a changed file never shrinks the set)
- Affected-set is idempotent (computing twice yields same result)

### Layer 3 — Oracle tests

Resolver output compared against `tsc --traceResolution` on fixture files. The TypeScript compiler is the oracle — Soll must agree with it on every resolution.

### Layer 4 — Integration tests

Full pipeline against real OSS repos. Build graph → assert no errors → assert workspace discovery → assert cross-package resolution → assert affected-set pruning → assert performance.

### Layer 5 (cross-cutting) — Mutation testing

cargo-mutants runs against each component to verify the test suite catches real bugs. Missed mutants in critical code (resolver, graph engine) are treated as test gaps to fix.

Configured via `.cargo/mutants.toml` with per-module examine/exclude globs.

---

## 4. Component Test Scenarios

### Parser

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Named import | `import { a } from './mod'` | `Import { names: ["a"], source: "./mod" }` |
| 2 | Default import | `import A from './mod'` | `Import { default: "A", source: "./mod" }` |
| 3 | Namespace import | `import * as M from './mod'` | `Import { namespace: "M", source: "./mod" }` |
| 4 | Side-effect import | `import './mod'` | `Import { side_effect: true, source: "./mod" }` |
| 5 | Dynamic import (literal) | `import('./mod')` | `DynamicImport { source: "./mod" }` |
| 6 | Dynamic import (non-literal) | `import(x)` | File-level fallback flagged |
| 7 | Named export | `export { a, b }` | `Export { names: ["a", "b"] }` |
| 8 | Default export | `export default function f(){}` | `Export { default: "f" }` |
| 9 | Wildcard re-export | `export * from './utils'` | `ReExport { wildcard: true, source: "./utils" }` |
| 10 | Named re-export | `export { a } from './utils'` | `ReExport { names: ["a"], source: "./utils" }` |
| 11 | Type-only import | `import type { T } from './mod'` | `Import { type_only: true, names: ["T"], source: "./mod" }` |
| 12 | TSX file | `<Component />` in `.tsx` | Parses without error, imports extracted |
| 13 | Non-TS import (CSS) | `import './styles.css'` | File-level edge, no symbol extraction |
| 14 | Non-TS import (JSON) | `import data from './data.json'` | File-level edge, no symbol extraction |
| 15 | Malformed file | Syntax errors | Graceful fallback, file-level treatment, diagnostic emitted |

### Resolver

| # | Scenario | Input | Expected |
|---|----------|-------|----------|
| 1 | Relative `.ts` | `./foo` → `./foo.ts` exists | Resolves to `./foo.ts` |
| 2 | Relative `.tsx` | `./Comp` → `./Comp.tsx` exists | Resolves to `./Comp.tsx` |
| 3 | Relative `.d.ts` | `./types` → `./types.d.ts` exists | Resolves to `./types.d.ts` |
| 4 | Index file | `./utils` → `./utils/index.ts` exists | Resolves to `./utils/index.ts` |
| 5 | `exports` (simple) | `"exports": "./dist/index.js"` | Resolves to package dist entry |
| 6 | `exports` (conditional) | `"import"` / `"require"` / `"default"` | Selects `import` condition |
| 7 | `exports` (subpath) | `"./utils"` in exports map | Resolves subpath |
| 8 | `exports` (wildcard) | `"./*": "./src/*.js"` | Resolves wildcard pattern |
| 9 | `main` fallback | No `exports`, has `"main"` | Falls back to main field |
| 10 | tsconfig `paths` | `@utils/*` → `src/utils/*` | Resolves alias |
| 11 | tsconfig `baseUrl` | `utils/foo` with baseUrl `src` | Resolves relative to baseUrl |
| 12 | Project references | `composite: true`, cross-project import | Resolves via project reference |
| 13 | `workspace:*` | `"dep": "workspace:*"` | Resolves to local package |
| 14 | `workspace:^` | `"dep": "workspace:^"` | Resolves to local package |
| 15 | `workspace:~` | `"dep": "workspace:~"` | Resolves to local package |
| 16 | Unresolvable specifier | `import 'nonexistent'` | Error with file path + span |
| 17 | Circular tsconfig extends | `a extends b extends a` | Error, cycle reported |

### Graph Engine

| # | Scenario | Expected |
|---|----------|----------|
| 1 | Simple edge | A imports B → edge A→B in graph |
| 2 | Transitive closure | A→B→C, change C → affected: {A, B, C} |
| 3 | Diamond dependency | A→B, A→C, B→D, C→D, change D → affected: {A, B, C, D} |
| 4 | Disconnected subgraph | A→B, C→D, change D → affected: {C, D} only |
| 5 | Cycle detection (file) | A→B→A → hard error with cycle path |
| 6 | Cycle detection (workspace) | pkg-a→pkg-b→pkg-a → hard error |
| 7 | Affected tests | Change util → affected includes test files importing util |
| 8 | Affected entry points | Change util → affected includes entry points depending on util |
| 9 | Content hash invalidation | File changes → hash changes → edges recomputed |
| 10 | Incremental no-change | No file changes → no recomputation |
| 11 | File-level fallback | Dynamic import → file-level edge, all dependents affected |

**Property tests (proptest):**

- DAG property: no cycles exist after graph construction
- Transitive closure completeness: affected set includes all reachable nodes
- Monotonicity: `affected(S) ⊆ affected(S ∪ {f})` for any file f
- Idempotency: `affected(S) == affected(affected(S) ∩ changed)`
- No false negatives: ambiguous imports (non-literal dynamic imports, unresolvable specifiers) always produce file-level edges that include all dependents — never exclude

### Store

| # | Scenario | Expected |
|---|----------|----------|
| 1 | Put/get round-trip | Store value, retrieve identical value |
| 2 | Missing key | Returns `None`, no error |
| 3 | Overwrite | New value replaces old |
| 4 | Cache invalidation | Hash changes → cached entry invalidated |
| 5 | Incremental update | Only changed files re-stored |
| 6 | Empty store | Operations on fresh store succeed |
| 7 | Concurrent reads | Multiple readers don't block |

### CLI

| # | Scenario | Expected |
|---|----------|----------|
| 1 | `soll graph` | JSON with `ok`, `data`, `errors`, `timing` |
| 2 | `soll affected` | Affected set in `{ ok, data, errors, timing }` envelope |
| 3 | `soll affected --explain` | Includes fallback rationale per affected file |
| 4 | `soll inspect` | File's imports, exports, dependents |
| 5 | `soll diagnostics` | Fallbacks, ambiguities, parse errors |
| 6 | `soll cache status` | Hit rate, stale entries, size |
| 7 | `soll cache clear` | Cache cleared, confirmation in response |
| 8 | JSON contract | Every command returns `{ ok, data, errors, timing }` |
| 9 | Error output | Errors include file path, span, code, message, help |
| 10 | `--format=pretty` | Human-readable rustc-style output |
| 11 | Timing fields | `totalMs`, `parseMs`, `resolveMs`, `graphMs` present |
| 12 | `soll strip` | Stripped file bytes (raw) or `{ ok, data, errors, timing }` (json) |

### Strip

| # | Scenario | Expected |
|---|----------|----------|
| 1 | Quote-style flip only | Output equals before bytes |
| 2 | Trailing-comma additions only | Output equals before bytes |
| 3 | Comment-only added with `--strip-comments` | Output equals before bytes |
| 4 | Identifier rename | Essential range covers the renamed identifier; surrounding bytes match before |
| 5 | Mixed quote-flip + rename | Original quote style preserved; rename reflected |
| 6 | Parse error in either side | `STRIP_PARSE_FAILED` diagnostic, no output |
| 7 | Non-UTF-8 input | `STRIP_INVALID_ENCODING` diagnostic, no output |
| 8 | New file (no before-side) | Output equals after bytes verbatim |
| 9 | CLI raw format | Stripped bytes written to stdout, exit 0 |
| 10 | CLI JSON format | `{ ok, data: { stripped, essentialBytes, totalBytes }, errors, timing }` envelope |
| 11 | `--strip-comments` flag respected | Comment-only changes ignored when flag set |

### napi Bindings

| # | Scenario | Expected |
|---|----------|----------|
| 1 | `buildGraph` | Returns graph object to JS |
| 2 | `getAffectedFiles` | Returns affected file list |
| 3 | `getAffectedTests` | Returns affected test file list |
| 4 | `getAffectedEntryPoints` | Returns affected entry point list |
| 5 | `explainAffected` | Returns explanation object |
| 6 | Error propagation | Rust errors become structured JS objects with `file`, `line`, `column`, `code`, `message`, `help` |
| 7 | Large graph perf | 10k+ file graph completes in <5s |

### xtask (plan/task/verify tooling)

| # | Scenario | Expected |
|---|----------|----------|
| 1 | `all_tasks_done` empty slice | Returns false |
| 2 | `all_tasks_done` mixed statuses | Returns false |
| 3 | `all_tasks_done` all done | Returns true |
| 4 | `compute_blocked_by` inverts depends_on | Correct inverse mapping |
| 5 | `find_task_index` case insensitive | Matches regardless of case |
| 6 | `is_unblocked` no deps | Returns true |
| 7 | `is_unblocked` deps all done | Returns true |
| 8 | `is_unblocked` deps not done | Returns false |
| 9 | Load valid plan | Parses tasks correctly |
| 10 | Load missing file | Error containing "failed to read" |
| 11 | Load malformed JSON | Error containing "failed to parse" |
| 12 | Save/load round-trip | Identical data after round-trip |
| 13 | Resolve plan finds todo first | Todo takes priority over done |
| 14 | Resolve plan falls back to done | Done returned when no todo |
| 15 | Resolve mutable rejects done | Error for archived plans |
| 16 | `atomic_move` creates dest dir | Directory created, file moved |
| 17 | `task list` with status filter | Filters correctly |
| 18 | `task show` unknown ID | Error "task not found" |
| 19 | `task start` pending→in-progress | Status and timestamp updated |
| 20 | `task done` in-progress→done | Status and timestamp updated |
| 21 | `task done` last task triggers archive | File moved to done/ |
| 22 | `task next` returns first unblocked | Respects depends_on |
| 23 | `plan create` scaffolds empty plan | Valid JSON with $schema |
| 24 | `plan create` rejects duplicate | Error "already exists" |
| 25 | `plan migrate` routes by completion | Done→done/, incomplete→todo/ |
| 26 | Verify steps without filter | 3 steps: fmt, clippy, nextest |
| 27 | Verify steps with filter | Produces -E test expression |

---

## 5. OSS Repository Test Suite

All repos must pass — failures are bugs. Repos are checked out on demand (not git submodules).

### Repo cache

A test helper clones repos at pinned commit hashes to `packages/jest/tests/.oss-cache/`. Existing clones are reused across runs. The cache directory is `.gitignore`d.

### Running

```bash
pnpm --filter @soll/jest test:oss   # sets SOLL_OSS=1
```

Without `SOLL_OSS=1`, all OSS tests gracefully skip (unit test run stays fast).

### Target repos

| Repo | Scenarios | What it tests |
|------|-----------|---------------|
| swr | 14 | Single-package, re-exports, workspace resolution |
| jest (monorepo) | 11 | Multi-package, cross-package imports, workspace topology |
| symbol tests | 6 | Symbol-level import/export extraction |

### Integration test pattern (per repo)

1. Build graph → assert no errors
2. Assert workspace discovery (expected package count)
3. Assert cross-package resolution (sampled imports resolve)
4. Assert affected-set pruning: affected set < total file count

---

## 6. Task Decomposition System

### Task tracking — JSON schema

Tasks are tracked in `docs/plans/todo/<plan-name>.json` (active) or `docs/plans/done/<plan-name>.json` (archived), checked into the repo.

```json
{
  "$schema": "...",
  "tasks": [
    {
      "id": "PARSER-001",
      "title": "Define parser types",
      "status": "pending | in-progress | done | blocked",
      "depends_on": ["CORE-001", "CORE-003"],
      "blocked_by": [],
      "objective": "SMART objective (1-2 sentences)",
      "context_files": ["src/parser/types.rs", "docs/tech-strategy.md"],
      "interface_contract": "Exact Rust type/trait signatures as a string",
      "test_file": "src/parser/tests.rs",
      "test_filter": "parser::tests::",
      "verify_command": "cargo xtask verify --filter parser::tests",
      "deliverables": ["src/parser/types.rs"],
      "notes": "Optional edge cases, links to docs",
      "assignee": null,
      "started_at": null,
      "completed_at": null
    }
  ],
  "phases": [
    {
      "id": 0,
      "name": "Foundation",
      "task_ids": ["CORE-001", "CORE-002", "CORE-003"]
    }
  ]
}
```

### Plan CLI

```bash
cargo xtask plan list                          # List all plans (todo + done)
cargo xtask plan create --name <name>          # Create empty plan in docs/plans/todo/
cargo xtask plan migrate                       # Migrate legacy tasks/*.json to docs/plans/
```

### Task CLI

```bash
cargo xtask task list --plan <name> [--status pending]    # List tasks, filter by status
cargo xtask task show --plan <name> <id>                  # Show full task details
cargo xtask task start --plan <name> <id>                 # Set status to in-progress, record timestamp
cargo xtask task done --plan <name> <id>                  # Set status to done, record timestamp (auto-archives when all done)
cargo xtask task next --plan <name>                       # First pending task with all deps done
```

### Core principles

- **Atomic testable unit**: one task = one testable artifact
- **Type-first decomposition**: types → errors → traits → impls → integration
- **Test-contract specification**: pre-written test files ARE the spec
- **No design decisions at implementation time**: all design is embedded in interface contracts
- **Machine-verifiable done**: `cargo xtask verify` exits 0

### SMART checklist

Every task must satisfy:

- **S**pecific — names exact files, types, test filter
- **M**easurable — done = `cargo xtask verify` exits 0
- **A**ctionable — completable from listed context files alone
- **R**elevant — produces artifact consumed by downstream task
- **T**imebound — single agent session scope

### Agent workflow

1. `cargo xtask task next` — select first pending task with all deps done
2. Read `context_files` + `test_file`
3. `cargo xtask verify --filter <test_filter>` — confirm RED
4. Implement deliverables
5. `cargo xtask verify --filter <test_filter>` — confirm GREEN
6. `cargo xtask verify` — full pipeline passes
7. `cargo xtask task done <id>`

### Phase overview

| Phase | Name | Focus |
|-------|------|-------|
| 0 | Foundation | Error types, string interner, common types |
| 1 | Parser | Types → import extraction → export extraction → entry point |
| 2 | Resolver | Types → extension probing → exports → tsconfig → workspace → reexports → oracle |
| 3 | Graph Engine | Types → DAG construction → cycle detection → affected-set → hashing → property tests |
| 4 | Store | Trait → backend → cache invalidation |
| 5 | CLI | Args → output contract → commands |
| 6 | napi Bindings | Surface → type conversion → Node.js tests |
| 7 | Integration | OSS repo tests → E2E smoke |

---

## 7. Test Fixture Strategy

- **Inline string fixtures** for parser unit tests — source code as string literals in the test
- **File-based fixtures** in `tests/fixtures/` for multi-file resolver and graph tests (small synthetic projects)
- **OSS repos** checked out on demand to `tests/.repo-cache/` via the test helper (cached across runs, `.gitignore`d)

---

## 8. Coverage and Quality Gates

No percentage targets. Quality gates:

- Every public function has at least one test
- Every error variant is exercised
- All graph invariants are property-tested
- All CLI commands have JSON output tests
- All OSS repos build without errors
- cargo-mutants: **zero missed mutants** in resolver and graph engine (critical path)
- Other components: missed mutants tracked, not blocking
