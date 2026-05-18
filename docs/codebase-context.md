# Codebase Context

Static import graph analyzer for TypeScript/TSX, Rust, Kotlin, and PHP. Scopes developer workflows to files affected by a change.

## Pipeline at a glance

```
git index/diff → discovery → parser → facts → resolver → graph → affected-set
                                                            ↕
                                                          store (segment files at .git/soll/packs/)
```

All paths are git-root-relative (`RootRelativePath`), never absolute.

## Deep-dive documents

| Topic | File | What's in it |
|-------|------|-------------|
| Data flow | [context/data-flow.md](context/data-flow.md) | Pipeline stages, incremental behavior, path conventions, output contract |
| Crates | [context/crates.md](context/crates.md) | Dependency graph, per-crate types and responsibilities |
| Blob store | [context/blob-store.md](context/blob-store.md) | Segment file format, locking, auto-compaction, reprepare, tombstone GC |
| npm packages | [context/packages.md](context/packages.md) | Adapter packages, napi binding, workspace layout |
| Code patterns | [context/code-patterns.md](context/code-patterns.md) | Interning, reducers, diagnostics, Vfs, zero-copy, testing |
| CI pipeline | [context/ci.md](context/ci.md) | Job graph, conditional scoping, publish/deploy flows |
| Workspace config | [context/workspace-config.md](context/workspace-config.md) | Cargo.toml, package.json, mise, formatters, soll.toml |
| Tree-sitter | [context/tree-sitter.md](context/tree-sitter.md) | Grammar submodule, patching workflow, language support |
| Scripts | [context/scripts.md](context/scripts.md) | Navigation helpers, benchmark scripts, conventions |
