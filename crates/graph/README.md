# soll-graph

Import graph construction and affected-set computation.

## Why this crate exists

This is soll's core engine. It takes parsed file facts and resolved module paths, builds a directed acyclic graph of file dependencies, and answers the question: "given these changed files, what else is affected?"

## Architecture position

```
discovery ─► facts ─► parser
                │         │
                ▼         ▼
            soll-graph
             │  │  │
             │  │  └── reducer pipeline (provisions)
             │  └── cycle detection
             └── affected-set (BFS)
                    │
                    ▼
              cli / napi / jni
```

Upstream: `soll-facts`, `soll-parser`, `soll-resolver`, `soll-store`, `soll-discovery`
Downstream: `soll-cli`, `soll-napi`, `soll-jni`

## Key concepts

### The graph

`ImportGraph` holds file nodes and directed edges. Each `FileNode` carries a path, file ID, and annotations. Each `FileEdge` has a kind (`Resolved`, `Unresolved`, `TypeOnly`, `Dynamic`, `SideEffect`) used for filtering and analysis.

### Affected-set computation

`AffectedSet::compute` walks the reverse graph (importedBy edges) from changed files via BFS to find all transitively affected files. `compute_with_deps` extends this to include external package changes from lockfile diffs.

Barrel files get special treatment: when a barrel changes, only importers consuming symbols actually exported by the barrel are included (not every importer).

### Reducer pipeline

The `FactsPipelineBuilder` orchestrates the full flow: fact extraction, base graph construction, then a composable chain of reducers that layer on provisions (tsconfig paths, workspaces, package manager resolution, barrels).

## How to use

The high-level entry point is `FactsPipelineBuilder`:

```rust
use soll_graph::{FactsPipelineBuilder, AffectedSet};

let result = FactsPipelineBuilder::new(root, files, &config)
    .build()?;

let affected = AffectedSet::compute(&changed_file_ids, &result.graph);
```

## How to develop

```bash
cargo nextest run -p soll-graph
cargo xtask verify --filter graph
cargo xtask verify
```
