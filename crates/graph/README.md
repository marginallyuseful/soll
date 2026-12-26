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

`ImportGraph` holds file nodes and directed edges. Each `FileNode` carries a path, file ID, and annotations. Each `FileEdge` has a kind (`Resolved`, `Unresolved`, `TypeOnly`, `Dynamic`, `SideEffect`, `PluginDeclaration`) used for filtering and analysis.

### Affected-set computation

`AffectedSet::compute` walks the reverse graph (importedBy edges) from changed files via BFS to find all transitively affected files. `compute_with_deps` extends this to include external package changes from lockfile diffs.

Barrel files get special treatment: when a barrel changes, only importers consuming symbols actually exported by the barrel are included (not every importer).

### TypeScript replay reducers

`TsReplayReducer` runs right after `ExactMatchReducer` in every configuration. `resolve.tsconfig-paths` has no effect. For script files (ts, tsx, js, jsx, mts, cts, mjs, cjs) it is the only resolver of bare and relative specifiers. It returns `Resolved`, `External` or `Unresolved`. A resolve error pushes a diagnostic whose code follows the error kind: `MalformedPackageJson` for a manifest error, `MalformedTsconfig` for a tsconfig error, `IoError` for an I/O error and `UnresolvedImport` for the rest. A bare specifier with an error is `Unresolved`. A relative specifier with an error gets the same diagnostic and then falls through to the later reducers, as does a relative specifier that TypeScript cannot resolve, such as an asset. `WorkspaceReducer` and `PackageManagerReducer` skip each import of a script file and resolve only the specifiers of other files.

`RootDirsReducer` runs after `CompiledOutputReducer` and before `ExtensionProbeReducer`. It resolves a `./` specifier through the `rootDirs` of the governing configuration. A file in the folder of the importer wins, also when it is ignored or untracked. The longest root that contains the candidate path is the matched root. For each `./` specifier the pipeline also keeps the edge to the file at the same path from the repository root, when that file is tracked and a runtime loader cannot take a file next to the importer. A file next to the importer is the exact path, the path with an added extension, or the TypeScript source of a `.js`, `.jsx`, `.mjs` or `.cjs` path. An `index` file in a folder of that name does not take the specifier. A declaration file never takes the specifier, because no runtime loader loads it. A `rootDirs` target in another folder also keeps the edge to the root file. Each declaration target, including the root file, adds an edge to its runtime sibling when that sibling exists.

`PackageNodeReducer` (it runs wherever `TsReplayReducer` runs) links each import of a workspace package that has no resolved file to one node for `<package dir>/package.json`. The node links to every file of the package, so a change to any package file selects the importers. The node can appear in the `files` of `soll affected`.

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
