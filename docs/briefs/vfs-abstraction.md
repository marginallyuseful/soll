# VFS Abstraction — Feature Brief

## Problem

All file I/O in the resolver, graph builder, and hasher is hardcoded to `std::fs`. This creates two pain points:

1. **Test friction.** Every resolver and graph test must create real files on disk via `tempdir()` + `std::fs::write`. This makes tests slow, platform-sensitive, and verbose — a typical test spends more lines on fixture setup than on assertions.
2. **No seam for future backends.** Memory-mapped I/O (`memmap2`), content-addressed caching, and WASM targets all require a filesystem abstraction. Without one, each will require a separate refactor across the same call sites.

## Goals

- Define a `Vfs` trait in `core` with the minimal surface needed today: read file contents, check file/directory existence.
- Thread `Vfs` through `parser` (graph builder reads source), `resolver` (extension probing, package.json reads, workspace discovery), and `graph` (content hashing).
- Provide two implementations: `OsFs` (delegates to `std::fs`) and `MemoryFs` (in-memory, for tests).
- Enable resolver and graph tests to run without touching the real filesystem.
- Zero performance regression for production paths — `OsFs` is a thin wrapper, no extra allocations.

## Non-goals

- Memory-mapped I/O (`memmap2`) — a future optimization that builds on this trait, not part of this change.
- Watching or notification (inotify/fsevents) — out of scope.
- WASM/browser VFS backend — future work enabled by this trait, not delivered here.
- Changing the integration test harness (`RepoFixture`) — it clones real repos and should keep using real I/O.
- Path abstraction (replacing `std::path::Path`/`PathBuf`) — paths stay as-is.

## Proposed approach

A `Vfs` trait in `crates/core` with three methods:

```
read_to_string(&self, path: &Path) -> io::Result<String>
read(&self, path: &Path) -> io::Result<Vec<u8>>
is_file(&self, path: &Path) -> bool
```

`OsFs` (zero-size struct, delegates to `std::fs`) is the default. `MemoryFs` (HashMap-backed) is test-only.

**Threading:** The `Resolve` trait gains a `&dyn Vfs` parameter (or resolvers hold `&Vfs` / `Arc<dyn Vfs>`). `GraphBuilder::build` accepts a `&dyn Vfs` and passes it to both file reads and the resolver. `probe_extensions` and `PackageJson::from_path` take `&dyn Vfs` instead of hitting `std::fs` directly. `ContentHash::from_file` and `hash_graph_files` take `&dyn Vfs`.

The trait is object-safe so it can be passed as `&dyn Vfs` without generics infecting every call site.

## Affected crates

| Crate | Change |
|-------|--------|
| `core` | Add `Vfs` trait, `OsFs`, `MemoryFs` |
| `resolver` | `Resolve` trait, `probe_extensions`, `PackageJson::from_path`, workspace discovery accept `&dyn Vfs` |
| `graph` | `GraphBuilder::build`, `ContentHash::from_file`, `hash_graph_files` accept `&dyn Vfs` |
| `parser` | No change (parser takes `&str`, not file paths) |
| `cli` / `napi` | Construct `OsFs` and pass it in — minimal wiring |
| `integration-tests` | Keep using `OsFs` with real repos |

## Open questions

1. **Trait location:** `core::vfs` module, or a new `crates/vfs` crate? Putting it in `core` avoids a new crate but grows `core`'s surface.
2. **`is_dir` needed?** `workspace_util::expand_workspace_globs` checks `is_dir()`. Should we add it to the trait or refactor the glob expansion to avoid it?
3. **Async future-proofing:** Should the trait be sync-only now with an async variant later, or use `MaybeSend` bounds from the start?
4. **`MemoryFs` scope:** Ship it behind `#[cfg(test)]` in `core`, or as a public API for downstream test consumers (napi tests, adapter tests)?
