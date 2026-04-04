# filescope-store

Cached fact types for the FileScope persistent cache layer.

## Why this crate exists

FileScope needs to cache parsed file facts (imports, exports, test cases) to
avoid re-parsing unchanged files on every run. This crate defines the
serialization-stable types that represent those facts on disk.

It intentionally has **no dependency on `filescope-core`** so that the cache
schema can evolve independently of the in-memory graph representation.

## Where it sits in the architecture

```
parser ──→ core types ──→ converter ──→ store types ──→ postcard bytes ──→ disk
disk ──→ postcard bytes ──→ store types ──→ converter ──→ core types ──→ graph
```

The `store` crate owns the boundary between in-memory facts and their serialized
form. Other crates convert to/from these types but never serialize directly.

## How to use it

```rust
use filescope_store::{CachedFileFact, CACHE_SCHEMA_VERSION};

// Serialize
let bytes = postcard::to_allocvec(&fact)?;

// Deserialize
let fact: CachedFileFact = postcard::from_bytes(&bytes)?;
```

## How to develop

```bash
cargo xtask verify --filter store_types   # run store-specific tests
cargo xtask verify                        # full pipeline
```
