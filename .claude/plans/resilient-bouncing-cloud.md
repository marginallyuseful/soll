# Plan: File Facts & Reducer Pipeline

## Context

The current `GraphBuilder` couples parsing, resolution, and graph construction into a single `build()` call. This makes caching coarse-grained, blocks parallelism, and forces every resolution strategy into the hot path. This plan introduces **FileFact** (pure per-file extraction), **FactsMap** (collection keyed by file id), **Reducers** (composable graph transforms), and **Custom Extractors** (tree-sitter `.scm` query plugins).

## Architecture

### Dependency direction (no circular deps)

```
core ← parser ← facts ← graph
```

- **core** (zero deps): FileCategory, Language, DataLanguage, FactSelector, RootRelativePath
- **facts** (deps: core, parser, xxhash-rust): FileFact, FactPayload, ContentHash, FactsMap, extractors. **No graph knowledge.**
- **graph** (deps: core, parser, facts, resolver): ImportGraph, FileNode, FileEdge, BaseGraphBuilder, reducer traits, Pipeline, built-in reducers. Uses `&FactsMap` directly.

### Key moves

- `ContentHash` moves from `graph/src/types.rs` → `facts/src/types.rs` (re-exported from graph for compat)
- `BaseGraphBuilder` lives in `graph` (needs ImportGraph)
- Reducer traits + all implementations in `graph`
- Old `GraphBuilder` preserved — equivalence proof runs both pipelines

### Backward compatibility

- `EdgeKind` defaults to `Resolved` in old `GraphBuilder` — existing tests pass
- Old `GraphBuilder` is not deleted

## Phases & Tasks (23 tasks, 8 phases)

### Phase 0: Foundation Types (core) — 3 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| CORE-001 | FileCategory, Language, DataLanguage enums | — | `core/src/category.rs` |
| CORE-002 | FactSelector struct | — | `core/src/selector.rs` |
| CORE-003 | RootRelativePath newtype | — | `core/src/path.rs` |

### Phase 1: Facts Crate Scaffold — 1 task

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| FACT-001 | Scaffold facts crate | CORE-001,002,003 | `crates/facts/` with Cargo.toml, lib.rs, README |

### Phase 2: FileFact + FactsMap — 4 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| FACT-002 | FileFact, ContentHash, FactsMap types | FACT-001 | `facts/src/types.rs` |
| FACT-003 | Single-file fact extraction | FACT-002 | `facts/src/extract.rs` |
| FACT-004 | FactsMap collection from file set | FACT-003 | `facts/src/collection.rs` |
| FACT-005 | Purity proptests | FACT-004 | `facts/tests/proptest_facts.rs` |

### Phase 3: Custom Extractors — 3 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| FACT-006 | Tree-sitter query runner | FACT-002 | `facts/src/custom/query_runner.rs` |
| FACT-007 | Built-in templates (jest-mocks, dynamic-requires, react-lazy) | FACT-006 | `facts/src/custom/templates.rs`, `.scm` files |
| FACT-008 | Extractor loading from filescope.toml | FACT-007 | `facts/src/custom/config.rs` |

### Phase 4: Base Graph + Edge Kinds — 2 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| GRAPH-001 | EdgeKind enum, extend FileEdge | FACT-005 | `graph/src/types.rs` extended |
| GRAPH-002 | BaseGraphBuilder | GRAPH-001 | `graph/src/base_build.rs` |

### Phase 5: Reducer Framework — 3 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| RED-001 | SpecifierResolution + ReducerContext | GRAPH-002 | `graph/src/reducer/types.rs` |
| RED-002 | SpecifierReducer, GraphReducer, EnrichmentReducer traits | RED-001 | `graph/src/reducer/traits.rs` |
| RED-003 | Pipeline executor | RED-002 | `graph/src/reducer/pipeline.rs` |

### Phase 6: Built-in Reducers — 4 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| RED-004 | ExtensionProbeReducer | RED-003 | `graph/src/reducer/builtins/extension_probe.rs` |
| RED-005 | WorkspaceReducer | RED-004 | `graph/src/reducer/builtins/workspace.rs` |
| RED-006 | TestClassifierReducer | RED-005 | `graph/src/reducer/builtins/test_classifier.rs` |
| RED-007 | ContentHash move + enrichment reducer | RED-006 | `graph/src/reducer/builtins/content_hash.rs` |

### Phase 7: Equivalence Proof — 3 tasks

| Task | Title | Depends | Deliverable |
|------|-------|---------|-------------|
| EQUIV-001 | FactsPipelineBuilder convenience constructor | RED-007 | `graph/src/facts_pipeline.rs` |
| EQUIV-002 | Equivalence tests (fixture-based) | EQUIV-001 | `graph/tests/equivalence_tests.rs` |
| EQUIV-003 | Equivalence proptests (random graphs) | EQUIV-002 | `graph/tests/equivalence_proptest.rs` |

## Critical Files

| File | Role |
|------|------|
| `crates/graph/src/types.rs` | Extend with EdgeKind; update ContentHash imports |
| `crates/graph/src/build.rs` | Old builder — backward compat, reference for equivalence |
| `crates/graph/src/hash.rs` | Update ContentHash import path |
| `crates/resolver/src/extension_probing.rs` | Pattern to port for ExtensionProbeReducer |
| `crates/resolver/src/typescript.rs` | Pattern to port for WorkspaceReducer |
| `crates/parser/src/types.rs` | ImportRecord/ExportRecord consumed by FileFact |

## Verification

- Each task: `cargo xtask verify --filter <test_filter>` exits 0
- Full pipeline: `cargo xtask verify` (fmt + clippy + all tests)
- Post-plan: `cargo xtask verify --post-plan` (+ mutation testing)
- EQUIV-002/003 (equivalence proof) is the definitive correctness verification

## Implementation approach

1. Create plan via `cargo xtask plan create --name file-facts`
2. Populate tasks via the task system
3. Write test files first (TDD), then implement
4. Run 3 parallel sub-agents for independent phases (Phase 0 tasks are all independent)
5. Sequential execution for dependent tasks within each phase
