# filescope-discovery

Automatic source file discovery for FileScope.

## Why this crate exists

Before FileScope can parse imports or build a dependency graph, it needs to know which source files exist in the project and which ones changed. This crate provides that "file discovery" layer, abstracting over git operations to produce a `SourceSnapshot` containing both the full file list and the optional change set.

## Architecture position

```
discovery crate
    │
    ├── types   — SourceSnapshot, DiscoveryMode, DiscoveryOptions
    └── error   — DiscoveryError (Git, Io, InvalidBaseRef)
```

Upstream of: parser, resolver, graph (they consume the snapshot).
Dependencies: none beyond `thiserror` (intentionally minimal).

## How to use

```rust
use filescope_discovery::{DiscoveryOptions, SourceSnapshot};

// Configure discovery with defaults (Auto mode, no change detection).
let opts = DiscoveryOptions::default();

// In the future, pass `opts` to a discoverer implementation:
// let snapshot = GitDiscoverer::new(root).discover(&opts)?;
```

## How to develop

```bash
# Run all discovery tests:
cargo nextest run -p filescope-discovery

# Run a specific test:
cargo xtask verify --filter types_tests

# Run the full pipeline:
cargo xtask verify
```
