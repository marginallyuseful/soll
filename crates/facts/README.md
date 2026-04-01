# filescope-facts

File-level fact extraction and caching for FileScope.

## Why this crate exists

FileScope's incremental graph construction needs stable, hashable snapshots of
per-file information — specifically which imports and exports each file declares,
and a deterministic content hash.  Without a dedicated crate for this, that
logic would bleed into the parser, resolver, and graph crates, creating tight
coupling and making it harder to add new source languages or custom fact kinds.

`filescope-facts` owns the full extraction pipeline: given a source file, parse
it with tree-sitter, pull out the facts that matter for graph construction, and
produce a deterministic hash that can be stored in the KV store and compared on
the next incremental run.

## Architecture position

```
filescope-facts
    │
    ├── types      — FileFact, FactHash, and related data types
    ├── extract    — single-file extraction (tree-sitter → FileFact)
    ├── collection — batch extraction with parallelism + deduplication
    └── custom     — extension points for user-defined fact kinds

Upstream:  filescope-parser (tree-sitter parsing)
           filescope-core   (shared types, string interner)
Downstream: filescope-graph (consumes FileFact to build/update the DAG)
            filescope-store (persists FactHash for incremental comparisons)
```

## How to use

```rust
// (Full API will be available after FACT-002 through FACT-004 are implemented.)
//
// Typical one-file extraction:
use filescope_facts::extract::extract_facts;
use std::path::Path;

let fact = extract_facts(Path::new("src/index.ts"), &source_text)?;
println!("{:?}", fact.imports);

// Batch extraction over a workspace:
use filescope_facts::collection::collect_facts;

let facts = collect_facts(&file_paths)?;
```

## How to develop

```bash
# Run all facts tests:
cargo nextest run -p filescope-facts

# Run a specific test:
cargo xtask verify --filter scaffold

# Run the full pipeline:
cargo xtask verify
```
