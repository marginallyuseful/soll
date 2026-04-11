# FileScope

Static import graph analyzer for TypeScript/TSX, Rust, Kotlin, and PHP projects. Scopes developer workflows — tests, lint, builds — to only the files affected by a change.

## What it does

FileScope builds a file-level import graph and computes the minimal affected set for any diff. Instead of running all tests when code changes, it determines exactly which tasks need to re-run.

- **Precise scoping** — file-level and best-effort symbol-level import analysis
- **No false negatives** — ambiguous cases conservatively expand to file-level
- **Fast** — Rust binary with content-hash caching for incremental updates
- **Explainable** — shows why each file/test was included in the affected set
- **Monorepo-ready** — workspace discovery, cross-package resolution, multiple tsconfigs

## How it works

1. Parses source files with tree-sitter (TS/TSX, Rust, Kotlin, PHP grammars) to extract imports and exports
2. Resolves modules using language-specific resolution (TS bundler semantics, Cargo module paths, etc.)
3. Builds a DAG of file dependencies with content hashes
4. Given a diff, walks the graph to compute the transitive affected set

## CLI

```sh
filescope affected --base main           # Files affected since main
filescope affected --files src/foo.ts    # Files affected by specific changes
filescope inspect src/baz.ts             # Show imports/exports for a file
filescope diagnose                       # Auto-detect provisions, show diagnostics
filescope config                         # Show active configuration
```

Output is machine-readable JSON by default.

## Tool adapters

Integration with developer tools happens through dedicated npm adapter packages:

- `@file-scopr/jest` — scoped test runs for Jest

Each adapter reads the tool's native config for test/file discovery and translates the affected set into tool-specific invocations.

## Architecture

- **Core:** Rust binary using tree-sitter for parsing, with git-aware content-addressed caching
- **Node binding:** napi-rs for zero-copy in-process calls from adapters

## License

Proprietary — closed source.
