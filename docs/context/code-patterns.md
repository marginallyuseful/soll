# Code Patterns

Recurring patterns across the codebase that agents should follow when implementing new features.

## Interned identifiers

`FileId`, `SymbolId`, `ModuleSpecifier` wrap `InternId` for O(1) equality comparisons. Never store raw strings for these — always intern.

```rust
// Creating a FileId
let file_id = FileId::from_root_relative(path, &mut interner);

// Comparing is integer equality
if file_id == other_file_id { /* ... */ }

// Resolving back to string
let path_str = interner.resolve(file_id.0);
```

All interned values go through `Interner` (single-threaded) or `ConcurrentInterner` (parallel contexts).

## Root-relative paths

All file paths use `RootRelativePath` — forward-slash, git-root-relative, no leading slash. This is enforced by `FileId::debug_assert_relative()` in debug builds (zero-cost in release).

Computed once at discovery time in `SourceSnapshot.all_files_relative`. Never construct absolute paths for graph nodes, edges, cache keys, or output.

## Reducer pipeline

Graph construction is a composable chain of `Reducer` trait implementations:

```rust
pub trait Reducer {
    fn reduce(&mut self, graph: &mut ImportGraph) -> Result<(), ReduceError>;
}

// Pipeline order:
// 1. BaseGraphBuilder — creates nodes from FactsMap
// 2. Specifier reducers — resolve imports to edges (ExtensionProbe, Workspace, etc.)
// 3. Graph reducers — structural transforms
// 4. Enrichment reducers — TestClassifier, ContentHash, etc.
```

To add new behavior, implement `Reducer` and insert into the pipeline at the right stage.

## Error collection (diagnostics)

Errors are `Diagnostic` values collected in `DiagnosticBag`. The pipeline never aborts on individual file errors — it continues and collects:

```rust
pub struct Diagnostic {
    pub file: FileId,
    pub span: Span,           // byte offset range in source
    pub code: ErrorCode,      // enumerated error codes
    pub message: String,
    pub context: Option<String>,  // 2-3 lines of surrounding source
    pub help: Option<String>,
}
```

- Parse failures → file gets file-level fallback edges (all dependents affected)
- Resolution failures → unresolvable import → file-level edge + diagnostic
- CLI renders diagnostics in rustc style (file:line:column)
- napi surfaces as structured JS objects

## Filesystem abstraction

`Vfs` trait abstracts file system operations. Two implementations:

- `OsFs` — real filesystem (production)
- `MemoryFs` — in-memory (unit tests, no I/O)

Always accept `&dyn Vfs` in functions that read files. Use `MemoryFs` in tests.

## Zero-copy discipline

Performance-critical path. Follow these rules:

1. **mmap source files** — parser/resolver operate on borrowed slices, never read into owned buffers
2. **Arena allocation** — graph nodes, edges, symbols in `bumpalo` arenas (no per-node heap allocs)
3. **String interning** — paths/specifiers/symbols are `u32` IDs, not owned strings
4. **Borrowed AST traversal** — tree-sitter nodes traversed in-place, extraction produces interned IDs + byte-range spans
5. **No `.clone()`** — prefer borrows, references, lifetimes. Cloning indicates a design problem.
6. **Parallel file processing** — rayon for independent parses; graph merge is single sync point
7. **Serialization** — postcard (compact binary), not JSON, for persisted data

**Allocation budget (steady-state incremental):**
- Zero heap allocs for unchanged files
- One mmap + one parse + arena alloc per changed file
- One KV store write per changed file's edges

## Docblock convention

All public items get docblocks explaining **why** and **how**, not just restating the name:

```rust
/// Identifies a source file within the import graph.
///
/// Wraps an [`InternId`] so that file paths are interned once and compared
/// cheaply by integer equality throughout the pipeline.
pub struct FileId(pub InternId);
```

## Testing patterns

| Layer | How | Where |
|-------|-----|-------|
| Unit | `#[cfg(test)]` in-module, no I/O, `MemoryFs` | Each crate's source files |
| Property | `proptest` for invariants (DAG, monotonicity, idempotency) | Crate test modules |
| Oracle | Resolver vs `tsc --traceResolution` | `packages/tsc-oracle/` |
| Integration | Full pipeline on real OSS repos | `crates/integration-tests/` |
| Mutation | `cargo-mutants` on critical paths | Configured in `.cargo/mutants.toml` |

## Workspace topology

`WorkspaceTopology` is discovered independently of graph construction:

```rust
let topology = WorkspaceDiscovery::discover(root, &fs)?;
// topology.packages: HashMap<String, WorkspacePackage>
```

Used by resolver (workspace protocol resolution), lockfile (package diffing), and CI (scope detection). Not coupled to graph crate.
