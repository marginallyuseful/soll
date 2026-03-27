# Plan: Create 5 plan files from brief 03-full-loop-jest.md

## Context

The feature brief at `docs/briefs/03-full-loop-jest.md` defines a 5-plan effort to build the full file-scopr pipeline (parse → resolve → graph) plus a Jest integration, validated against a real ~787-file pnpm monorepo. Currently only `crates/core/` (empty) and `crates/xtask/` (implemented) exist. This plan creates the 5 JSON plan files in `plans/todo/` with fully specified SMART tasks.

## What to create

### 5 plan files

1. `plans/todo/01-foundation.json` — 5 tasks (CORE-001 through CORE-005)
2. `plans/todo/02-parser.json` — 9 tasks (PARSER-001 through PARSER-009)
3. `plans/todo/03-resolver.json` — 8 tasks (RESOLVER-001 through RESOLVER-008)
4. `plans/todo/04-graph.json` — 8 tasks (GRAPH-001 through GRAPH-008)
5. `plans/todo/05-napi-jest.json` — 8 tasks (NAPI-001 through NAPI-008)

Total: 38 tasks across 5 plans.

### Also update

- `Cargo.toml` (workspace root) — add `crates/parser`, `crates/resolver`, `crates/graph`, `crates/napi` to workspace members

## Task decomposition

### Plan 1: `01-foundation` (core crate)

| ID | Title | Depends On | Phase | Deliverables |
|----|-------|-----------|-------|-------------|
| CORE-001 | Define error codes and diagnostic types | — | 0: Error Infrastructure | `crates/core/src/error.rs` |
| CORE-002 | Define string interner | — | 0: Error Infrastructure | `crates/core/src/interner.rs` |
| CORE-003 | Define FileId, SymbolId, ModuleSpecifier | CORE-002 | 1: Core ID Types | `crates/core/src/ids.rs` |
| CORE-004 | Define workspace discovery types and trait | CORE-003 | 1: Core ID Types | `crates/core/src/workspace.rs` |
| CORE-005 | Wire core lib.rs and Cargo.toml | CORE-001..004 | 2: Integration | `crates/core/src/lib.rs`, `crates/core/Cargo.toml` |

**Key types:** `Span`, `ErrorCode`, `Diagnostic`, `DiagnosticBag`, `InternId`, `Interner`, `FileId`, `SymbolId`, `ModuleSpecifier`, `InternerExt` trait, `WorkspacePackage`, `WorkspaceTopology`, `WorkspaceDiscovery` trait.

### Plan 2: `02-parser` (parser crate)

| ID | Title | Depends On | Phase | Deliverables |
|----|-------|-----------|-------|-------------|
| PARSER-001 | Define parser IR types | CORE-005 | 0: Types & Scaffold | `crates/parser/src/types.rs` |
| PARSER-002 | Scaffold parser crate | PARSER-001 | 0: Types & Scaffold | `crates/parser/src/lib.rs`, `Cargo.toml`, `src/typescript.rs` |
| PARSER-003 | Extract named, default, namespace imports | PARSER-002 | 1: Import Extraction | `crates/parser/src/typescript.rs` |
| PARSER-004 | Extract side-effect and dynamic imports | PARSER-003 | 1: Import Extraction | `crates/parser/src/typescript.rs` |
| PARSER-005 | Extract type-only imports | PARSER-003 | 1: Import Extraction | `crates/parser/src/typescript.rs` |
| PARSER-006 | Extract named and default exports | PARSER-002 | 2: Export Extraction | `crates/parser/src/typescript.rs` |
| PARSER-007 | Extract re-exports (wildcard and named) | PARSER-006 | 2: Export Extraction | `crates/parser/src/typescript.rs` |
| PARSER-008 | Handle non-TS imports and malformed files | PARSER-003 | 3: Special Cases | `crates/parser/src/typescript.rs` |
| PARSER-009 | Extract test case blocks with symbol usage | PARSER-003, PARSER-006 | 3: Special Cases | `crates/parser/src/typescript.rs` |

**Key types:** `ImportRecord`, `ImportedName`, `ExportRecord`, `ExportKind`, `ExportedName`, `DynamicImportRecord`, `TestCaseRecord`, `TestCaseKind`, `ParsedFile`. Top-level function: `parse_typescript(source, file_id, interner, diagnostics) -> ParsedFile`.

### Plan 3: `03-resolver` (resolver crate)

| ID | Title | Depends On | Phase | Deliverables |
|----|-------|-----------|-------|-------------|
| RESOLVER-001 | Define resolver types and Resolve trait | CORE-005 | 0: Types & Scaffold | `crates/resolver/src/types.rs` |
| RESOLVER-002 | Scaffold resolver crate | RESOLVER-001 | 0: Types & Scaffold | `crates/resolver/src/lib.rs`, `Cargo.toml` |
| RESOLVER-003 | Implement extension probing | RESOLVER-002 | 1: Probing & Pkg | `crates/resolver/src/extension_probing.rs` |
| RESOLVER-004 | Parse package.json main and exports | RESOLVER-002 | 1: Probing & Pkg | `crates/resolver/src/package_json.rs` |
| RESOLVER-005 | Implement pnpm workspace discovery | RESOLVER-004, CORE-004 | 2: Workspace | `crates/resolver/src/pnpm_discovery.rs` |
| RESOLVER-006 | Implement workspace protocol resolution | RESOLVER-005 | 2: Workspace | `crates/resolver/src/typescript.rs` |
| RESOLVER-007 | Implement TypeScriptResolver | RESOLVER-003, RESOLVER-004, RESOLVER-006 | 3: Full Resolver | `crates/resolver/src/typescript.rs` |
| RESOLVER-008 | Implement barrel re-export resolution | RESOLVER-007, PARSER-007 | 3: Full Resolver | `crates/resolver/src/barrel.rs` |

**Key types:** `ResolvedModule` (Source | External), `Resolve` trait, `PackageJson`, `ExportsField`, `PnpmWorkspaceDiscovery` (implements `WorkspaceDiscovery`), `TypeScriptResolver` (implements `Resolve`), `BarrelResolver`.

### Plan 4: `04-graph` (graph crate)

| ID | Title | Depends On | Phase | Deliverables |
|----|-------|-----------|-------|-------------|
| GRAPH-001 | Define graph node and edge types | CORE-005 | 0: Types & Scaffold | `crates/graph/src/types.rs` |
| GRAPH-002 | Scaffold graph crate | GRAPH-001 | 0: Types & Scaffold | `crates/graph/src/lib.rs`, `Cargo.toml` |
| GRAPH-003 | Implement GraphBuilder | GRAPH-002, PARSER-007, RESOLVER-007 | 1: DAG Construction | `crates/graph/src/build.rs` |
| GRAPH-004 | Implement cycle detection | GRAPH-003 | 2: Cycle Detection | `crates/graph/src/cycles.rs` |
| GRAPH-005 | Implement affected-set computation | GRAPH-003 | 3: Affected Set | `crates/graph/src/affected.rs` |
| GRAPH-006 | Implement affected test cases (symbol granularity) | GRAPH-005, PARSER-009 | 3: Affected Set | `crates/graph/src/affected.rs` |
| GRAPH-007 | Property tests for graph invariants | GRAPH-004, GRAPH-005 | 4: Quality | `crates/graph/tests/property_tests.rs` |
| GRAPH-008 | Implement content hashing | GRAPH-001 | 4: Quality | `crates/graph/src/hash.rs` |

**Key types:** `FileNode`, `FileEdge`, `ImportGraph` (with `imports` forward index + `imported_by` reverse index), `AffectedSet`, `AffectedTestCase`, `ContentHash`.

### Plan 5: `05-napi-jest` (napi + Jest adapter)

| ID | Title | Depends On | Phase | Deliverables |
|----|-------|-----------|-------|-------------|
| NAPI-001 | Scaffold napi crate | GRAPH-005 | 0: napi Scaffold | `crates/napi/Cargo.toml`, `src/lib.rs`, `build.rs` |
| NAPI-002 | Define JS-facing types and conversions | NAPI-001 | 0: napi Scaffold | `crates/napi/src/conversions.rs` |
| NAPI-003 | Implement buildGraph napi function | NAPI-002, GRAPH-003 | 1: napi Functions | `crates/napi/src/graph_api.rs` |
| NAPI-004 | Implement getAffectedFiles/Tests/TestCases | NAPI-003 | 1: napi Functions | `crates/napi/src/graph_api.rs` |
| NAPI-005 | Create @file-scopr/jest package scaffold | NAPI-004 | 2: Jest Adapter | `packages/jest/package.json`, `src/index.ts` |
| NAPI-006 | Implement Jest file-granularity mode | NAPI-005 | 2: Jest Adapter | `packages/jest/src/index.ts` |
| NAPI-007 | Implement Jest symbol-granularity mode | NAPI-006, GRAPH-006 | 2: Jest Adapter | `packages/jest/src/index.ts` |
| NAPI-008 | Integration test against target repo | NAPI-007, RESOLVER-008 | 3: Integration | `tests/integration/target_repo.rs` |

**Key napi types:** `JsGraphOptions`, `JsAffectedFile`, `JsAffectedTestCase`, `JsDiagnostic`, `JsGraphResult`, `JsAffectedResult`.

**Jest adapter exports:** `getAffectedTests(config) -> { testPathPattern, testNamePattern, affectedTestFiles, affectedTestCases, skipped }`.

## Cross-plan dependency chain

```
CORE-005 ─┬─> PARSER-001..009
           ├─> RESOLVER-001..008  ─┐
           └─> GRAPH-001..002      │
                                   ├─> GRAPH-003 ─> GRAPH-004..008
               PARSER-007  ────────┘
               PARSER-009  ──────────> GRAPH-006
               GRAPH-005  ──────────> NAPI-001..008
               RESOLVER-008 ────────> NAPI-008
```

## Key design decisions embedded in tasks

1. **Interner is per-session** — created once per graph build, passed as `&mut`, no global state
2. **DiagnosticBag collects errors** — pipeline continues past individual file failures
3. **BarrelResolver is post-parse** — runs after all files are parsed (needs full ParsedFile map)
4. **napi rebuilds graph each call** — no persistent store for initial loop
5. **Jest adapter is pure TypeScript** — calls napi bindings, formats results
6. **Test case symbol usage is lexical** — identifier name matching against imports (conservative, no false negatives)
7. **WorkspaceTopology pre-indexes by name** — O(1) package lookup

## Implementation order

Plans execute sequentially: 01-foundation → 02-parser → 03-resolver → 04-graph → 05-napi-jest. Within each plan, `cargo xtask task next` picks the first unblocked pending task. Cross-plan dependencies mean some plans can partially overlap (e.g. parser and resolver type tasks can start as soon as CORE-005 is done).

## Verification

After creating all 5 plan files:
```bash
cargo xtask plan list                              # verify all 5 plans appear
cargo xtask task list --plan 01-foundation         # verify 5 tasks
cargo xtask task list --plan 02-parser             # verify 9 tasks
cargo xtask task list --plan 03-resolver           # verify 8 tasks
cargo xtask task list --plan 04-graph              # verify 8 tasks
cargo xtask task list --plan 05-napi-jest          # verify 8 tasks
cargo xtask task next --plan 01-foundation         # should return CORE-001 or CORE-002
```
