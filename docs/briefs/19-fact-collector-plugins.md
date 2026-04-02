# Brief: Migrate Custom Extractors from Tree-sitter to oxc

## Problem Statement

The custom extractor system in `crates/facts/src/custom/` provides user-configurable pattern detection (jest.mock, require(), React.lazy) via tree-sitter S-expression queries. After COP-006 replaces the core parser with oxc, this system breaks:

1. **`QueryRunner`** uses `tree_sitter::Parser`, `tree_sitter::Query`, and `tree_sitter::QueryCursor` directly — all removed after COP-006.
2. **`BuiltinTemplate`** stores S-expression query strings (`.scm` format) — a tree-sitter-specific query language with no oxc equivalent.
3. **`ExtractorConfig` / `build_runners`** loads `.scm` files from disk and compiles them via tree-sitter — the entire pipeline is tree-sitter-coupled.
4. The custom extractors are **not timed** — they're invisible in the CLI's timing output.
5. **Test case extraction is hardcoded in the core parser** — `parse_typescript` extracts `describe`/`it`/`test` calls inline, duplicating the kind of pattern-matching work that should be a collector.

The existing system has ~50 tests across 3 test files (`query_runner_tests.rs`, `template_tests.rs`, `config_tests.rs`) that all depend on tree-sitter.

## What the current system does

### Architecture
```
filescope.toml  ──→  load_extractors()  ──→  Vec<ExtractorConfig>
                                                    │
BuiltinTemplate::all()  ────────────────────────────┘
                                                    │
                                              build_runners()
                                                    │
                                              Vec<(String, QueryRunner)>
                                                    │
                                              QueryRunner::run(source)
                                                    │
                                              Vec<QueryCapture { capture_name, text, span }>
```

### Built-in templates
| Template | Pattern | Query |
|----------|---------|-------|
| `JestMock` | `jest.mock('./path')` | S-expression matching `call_expression` with `jest.mock` callee |
| `DynamicRequire` | `require('./path')` | S-expression matching `call_expression` with `require` callee |
| `ReactLazy` | `React.lazy(() => import('./path'))` | S-expression matching `import()` inside any call |

### User-defined extractors
Users declare `[[extractors]]` in `filescope.toml` with a name, `.scm` query file path, and target language. These are loaded at startup and compiled into `QueryRunner` instances alongside the built-ins.

## Design: oxc-based replacement

### Key insight: oxc has no query language

tree-sitter provides a declarative S-expression query language — you write patterns, it matches them. oxc has no equivalent. The replacement must use **Rust visitor code** to match patterns.

This means:
- **Built-in patterns** become Rust structs implementing a trait, using `oxc_ast::Visit` to walk the AST
- **User-defined patterns** can no longer be `.scm` files — they need a different approach

### Core vs Plugin boundary

The extraction pipeline has two distinct layers:

**Core** — always runs, produces the foundational `FileFact` fields. These are not pluggable because every downstream consumer depends on them:
- **ContentHash** — xxHash3 of file bytes; used for cache invalidation
- **ImportExport** — static imports, exports, dynamic `import()` calls; the edges of the import graph

**Plugins (FactCollectors)** — optional, named, individually timed. Each walks the oxc AST after the core parse and contributes additional facts. These can be added/removed without affecting the core pipeline:
- **TestCase** — detects `describe`/`it`/`test` calls, extracts test names and imported symbols used in callbacks
- **JestMock** — detects `jest.mock('./path')` calls, produces additional dependency edges
- **DynamicRequire** — detects `require('./path')` calls, produces additional dependency edges
- **ReactLazy** — detects `import()` inside lazy callbacks, produces additional dependency edges

This means **test case extraction moves out of `parse_typescript`** into a `TestCaseCollector`. Currently `parse_typescript` calls `extract_test_cases` inline — this becomes a collector that receives the same AST. The core `ParsedFile` struct changes: `test_cases` moves from a required field to an optional contribution merged after collectors run.

### FactCollector trait

```rust
/// A named pattern detector that extracts additional facts from source files.
///
/// Fact collectors run after the core parse (import/export/content-hash).
/// Each collector walks the oxc AST looking for specific patterns and produces
/// typed contributions that are merged into the FileFact.
///
/// Collectors are independent — they do not see each other's output.
pub trait FactCollector: std::fmt::Debug + Send + Sync {
    /// Human-readable name for timing output and diagnostics.
    fn name(&self) -> &str;

    /// Languages this collector applies to.
    fn languages(&self) -> &[Language];

    /// Extract facts from a single file's parsed AST.
    ///
    /// Receives the oxc Program AST, source text, and the import records
    /// already extracted by the core parse (useful for TestCaseCollector
    /// which needs to know which symbols were imported).
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput;
}

/// Read-only context passed to each fact collector.
pub struct CollectorContext<'a> {
    /// The oxc Program AST (lives in the allocator).
    pub program: &'a oxc_ast::ast::Program<'a>,
    /// The file's raw source content.
    pub source: &'a str,
    /// Root-relative path to the file.
    pub path: &'a RootRelativePath,
    /// File identifier.
    pub file_id: FileId,
    /// Whether the file uses TSX grammar.
    pub is_tsx: bool,
    /// Import records already extracted by the core parse.
    /// Useful for TestCaseCollector to determine which symbols are imported.
    pub imports: &'a [ImportRecord],
}

/// Output from a single collector invocation.
#[derive(Debug, Default)]
pub struct CollectorOutput {
    /// Additional dependency edges discovered by this collector.
    pub dynamic_imports: Vec<DynamicImportRecord>,
    /// Test cases detected by this collector.
    pub test_cases: Vec<TestCaseRecord>,
}
```

### Built-in collector implementations

Each built-in uses `oxc_ast::Visit` to walk the AST and match specific call patterns:

**TestCaseCollector** (`"TestCase"`): Visits `CallExpression` nodes, checks for callee `Identifier` with name in `{"describe", "it", "test"}`. Extracts test name from first string argument. Scans the callback body for `Identifier` references matching imported symbol names (from `ctx.imports`). Produces `CollectorOutput { test_cases, .. }`. This replaces the inline `extract_test_cases` / `extract_test_cases_recursive` code currently in `parse_typescript`.

**JestMockCollector** (`"JestMock"`): Visits `CallExpression` nodes, checks for `callee` being a `MemberExpression` with `object.name == "jest"` and `property.name == "mock"`, extracts the first string argument as a dependency edge. Produces `CollectorOutput { dynamic_imports, .. }`.

**DynamicRequireCollector** (`"DynamicRequire"`): Visits `CallExpression` nodes, checks for `callee` being an `Identifier` with `name == "require"`, extracts the first string argument. Produces `CollectorOutput { dynamic_imports, .. }`.

**ReactLazyCollector** (`"ReactLazy"`): Visits `ImportExpression` nodes (oxc has a dedicated node type), extracts the string argument. This is simpler than the tree-sitter version which needed pattern matching on `call_expression` with `import` function. Produces `CollectorOutput { dynamic_imports, .. }`.

### Pipeline change

Before (monolithic):
```
parse_typescript():
  1. oxc parse → Program AST
  2. extract imports          ← core
  3. extract exports          ← core
  4. extract dynamic imports  ← core
  5. extract test cases       ← hardcoded, should be plugin
  6. drop AST
  → ParsedFile { imports, exports, dynamic_imports, test_cases }
```

After (core + plugins):
```
parse_typescript(collectors):
  1. oxc parse → Program AST
  2. extract imports          ← core
  3. extract exports          ← core
  4. extract dynamic imports  ← core
  → CoreParsedFile { imports, exports, dynamic_imports }

  5. for each collector:
       time(collector.collect(program, source, imports))
     → Vec<(name, duration, CollectorOutput)>

  6. merge: core dynamic_imports ++ collector dynamic_imports
           collector test_cases
  7. drop AST
  → ParsedFile { imports, exports, dynamic_imports, test_cases }
```

The `ParsedFile` output type stays the same — downstream code is unaffected. The difference is that `test_cases` and additional `dynamic_imports` now come from collectors instead of hardcoded extraction functions.

### Timing integration

Each collector is timed individually, producing per-collector named timing that flows into the existing `ReducerGroupTiming` pattern from COP-005:

```json
{
  "timing": {
    "factsMs": 35,
    "factCollectors": {
      "totalMs": 5,
      "items": [
        { "name": "TestCase", "ms": 3 },
        { "name": "JestMock", "ms": 1 },
        { "name": "DynamicRequire", "ms": 0 },
        { "name": "ReactLazy", "ms": 1 }
      ]
    }
  }
}
```

### Plugin registration

The collector list is **not hardcoded** — it's composed by the caller. Different entry points slot in the collectors they need:

```rust
/// Registry of fact collectors, composed at pipeline construction time.
///
/// Callers add only the collectors relevant to their use case.
/// The registry owns the collectors and provides iteration + timing.
pub struct FactCollectorRegistry {
    collectors: Vec<Box<dyn FactCollector>>,
}

impl FactCollectorRegistry {
    pub fn new() -> Self { ... }

    /// Add a collector to the registry.
    pub fn add(&mut self, collector: impl FactCollector + 'static) -> &mut Self { ... }

    /// Convenience: add all default collectors (TestCase, JestMock, DynamicRequire, ReactLazy).
    pub fn with_defaults(mut self) -> Self { ... }
}
```

**Use case examples:**

| Consumer | Collectors needed |
|----------|-------------------|
| `@filescope/jest` adapter | TestCase + JestMock |
| `@filescope/vitest` adapter | TestCase |
| Bundler / tree-shake analysis | ReactLazy |
| CI lint scoping | (none — core import/export edges suffice) |
| CLI `filescope affected` (default) | All 4 defaults |

The CLI registers all defaults. Adapters (napi callers) compose the set they need:

```rust
// In the jest adapter
let registry = FactCollectorRegistry::new()
    .add(TestCaseCollector::new())
    .add(JestMockCollector::new());

// In a bundler adapter
let registry = FactCollectorRegistry::new()
    .add(ReactLazyCollector::new());

// CLI default
let registry = FactCollectorRegistry::new().with_defaults();
```

**CLI collector selection:** The CLI exposes a `--collectors` flag that accepts a comma-separated list of known collector names. Collectors are **always opt-in** — when omitted, no collectors run (core import/export edges only):

```bash
# Default: no collectors, core only (fastest)
filescope affected --base main

# Opt in to specific collectors
filescope affected --base main --collectors test-case,jest-mock

# All built-in collectors
filescope affected --base main --collectors all
```

Known collector names: `test-case`, `jest-mock`, `dynamic-require`, `react-lazy`, `all`. Unknown names produce a hard error listing valid options.

The registry is passed into `FactsPipelineBuilder` and threaded through to `parse_typescript` / `extract_file_fact`.

### Config integration

The tree-sitter-based `ExtractorConfig` / `load_extractors` / `filescope.toml` `[[extractors]]` system is removed. User-authored `.scm` query files are no longer supported since oxc has no query language.

Future user extensibility (custom pattern DSL, WASM plugins) is a separate concern and will use the `FactCollector` trait as its integration point.

## Migration summary

| Current (tree-sitter) | New (oxc) |
|------------------------|-----------|
| `QueryRunner` (tree-sitter parser + query) | `FactCollector` trait + oxc `Visit` |
| `BuiltinTemplate` enum (S-expression strings) | `TestCaseCollector`, `JestMockCollector`, `DynamicRequireCollector`, `ReactLazyCollector` structs |
| `ExtractorConfig` + `filescope.toml` loading | Removed (hardcoded collector list) |
| `QueryCapture { capture_name, text, span }` | `CollectorOutput { dynamic_imports, test_cases }` |
| `.scm` query files on disk | Rust code in collector impls |
| `extract_test_cases` hardcoded in `parse_typescript` | `TestCaseCollector` plugin |
| No timing | Per-collector `ReducerGroupTiming` in CLI output |
| `parse_typescript` does everything | Core does import/export only; plugins do the rest |

## Files affected

### Remove
- `crates/facts/src/custom/query_runner.rs`
- `crates/facts/src/custom/templates.rs`
- `crates/facts/src/custom/config.rs`
- `crates/facts/tests/query_runner_tests.rs`
- `crates/facts/tests/template_tests.rs`
- `crates/facts/tests/config_tests.rs`

### Create
- `crates/facts/src/custom/traits.rs` — `FactCollector` trait, `CollectorContext`, `CollectorOutput`
- `crates/facts/src/custom/test_case.rs` — `TestCaseCollector` (moved from parser)
- `crates/facts/src/custom/jest_mock.rs` — `JestMockCollector`
- `crates/facts/src/custom/dynamic_require.rs` — `DynamicRequireCollector`
- `crates/facts/src/custom/react_lazy.rs` — `ReactLazyCollector`
- `crates/facts/tests/fact_collector_tests.rs` — tests for all 4 collectors + trait

### Modify
- `crates/facts/src/custom/mod.rs` — re-export new modules
- `crates/facts/src/extract.rs` — run collectors after core parse
- `crates/parser/src/typescript.rs` — remove `extract_test_cases`, accept collectors param or expose AST
- `crates/cli/src/output.rs` — add `factCollectors` to `Timing`
- `crates/graph/src/facts_pipeline.rs` — pass collectors through pipeline
- `crates/facts/Cargo.toml` — add `oxc_ast` dependency

### Create
- `crates/facts/src/custom/registry.rs` — `FactCollectorRegistry` with `add()`, `with_defaults()`

## Scope

- Define `FactCollector` trait with `name()`, `languages()`, `collect()`
- Define `FactCollectorRegistry` with `add()`, `with_defaults()`, iteration, timing
- Implement 4 built-in collectors: TestCase, JestMock, DynamicRequire, ReactLazy
- Move test case extraction from `parse_typescript` core into `TestCaseCollector`
- Thread `FactCollectorRegistry` through `FactsPipelineBuilder` → `collect_facts` → `extract_file_fact` → `parse_typescript`
- CLI registers `with_defaults()`; napi exposes collector composition to adapters
- Add per-collector timing to CLI output (reuse `ReducerGroupTiming`)
- Remove tree-sitter-based `QueryRunner`, `BuiltinTemplate`, `ExtractorConfig`
- Port all existing test scenarios to the new collector implementations

## Out of scope

- User-defined collectors via config (WASM/dylib plugins, custom pattern DSL — future, uses `FactCollector` trait as integration point)
- `filescope.toml` `[[extractors]]` support (removed; future plugin system will use the trait)
- ContentHash or ImportExport as plugins (these are core — always required, not optional)
