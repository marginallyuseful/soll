# soll-core

Shared types and utilities used by every other soll crate.

## Why this crate exists

Every crate in the workspace needs common building blocks: file identifiers, diagnostic errors, path normalization, workspace topology, and a filesystem abstraction for testing. Centralizing these in `soll-core` keeps the rest of the codebase consistent and avoids circular dependencies.

## Architecture position

```
soll-core
    │
    ├── ids        — FileId, ModuleSpecifier, SymbolId (interned handles)
    ├── interner   — String deduplication (Interner, ConcurrentInterner)
    ├── path       — RootRelativePath (portable forward-slash paths)
    ├── vfs        — Filesystem abstraction (OsFs for production, MemoryFs for tests)
    ├── error      — Diagnostic, DiagnosticBag, ErrorCode, Span
    ├── config     — SollConfig (soll.toml parsing)
    ├── workspace  — WorkspaceTopology, WorkspacePackage, WorkspaceDiscovery
    ├── category   — Language, FileCategory, DataLanguage
    ├── selector   — FactSelector (controls which collectors run)
    └── annotations — Typed metadata bags for graph nodes
```

All other crates depend on `soll-core`. Nothing in `soll-core` depends on other workspace crates.

## How to use

```rust
use soll_core::{Interner, FileId, RootRelativePath, OsFs, Vfs};

// Intern file paths for cheap equality checks.
let mut interner = Interner::new();
let id: FileId = FileId(interner.intern("src/index.ts"));

// Portable paths (always forward-slash, always root-relative).
let path = RootRelativePath::new("src/utils/helpers.ts");

// Filesystem abstraction — swap OsFs for MemoryFs in tests.
let fs = OsFs;
let contents = fs.read_to_string(&root.join("src/index.ts"));
```

## How to develop

```bash
cargo nextest run -p soll-core
cargo xtask verify --filter core
cargo xtask verify
```
