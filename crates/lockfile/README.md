# filescope-lockfile

Lockfile parsing, composite hashing, and dependency diff for FileScope.

## Why this crate exists

FileScope's affected-set calculation is source-file-centric. Without this crate, a `pnpm install` or lockfile update produces zero changed source files, even though every file importing an updated package should be considered affected. This crate closes that false-negative gap by detecting which external packages changed between two lockfile snapshots and feeding them into the affected-set BFS.

## Architecture position

```
lockfile crate
    │
    ├── parser (LockfileParser trait + dispatch)
    │     ├── parsers/npm.rs    — package-lock.json v1/v2/v3
    │     ├── parsers/pnpm.rs   — pnpm-lock.yaml v6/v9
    │     ├── parsers/yarn_classic.rs — yarn.lock v1 (custom format)
    │     ├── parsers/yarn_berry.rs  — yarn.lock v2+ (YAML)
    │     └── parsers/bun.rs    — bun.lock (JSONC)
    │
    ├── composite — BLAKE3 bottom-up composite hashing (Tarjan SCC)
    ├── diff      — compare two composite-hash maps → changed package names
    └── types     — PackageSnapshot, ParsedLockfile, PackageCompositeHash, LockfileFormat
```

Downstream: the diff output feeds into `filescope-graph::affected::AffectedSet::compute_with_deps`.

## How to use

```rust
use filescope_lockfile::parser::parser_for_path;
use filescope_lockfile::composite::compute_composite_hashes;
use filescope_lockfile::diff::diff_lockfiles;
use std::path::Path;

// Parse two lockfile snapshots.
let parser = parser_for_path(Path::new("pnpm-lock.yaml")).unwrap();
let old_lockfile = parser.parse(&old_content).unwrap();
let new_lockfile = parser.parse(&new_content).unwrap();

// Compute composite hashes.
let old_hashes = compute_composite_hashes(&old_lockfile);
let new_hashes = compute_composite_hashes(&new_lockfile);

// Diff: get changed package names.
let changed = diff_lockfiles(&old_hashes, &new_hashes);

// Feed into affected-set computation.
let affected = AffectedSet::compute_with_deps(&changed_files, &changed, &graph);
```

## How to develop

```bash
# Run all lockfile tests:
cargo nextest run -p filescope-lockfile

# Run a specific parser test:
cargo xtask verify --filter lockfile_parse_pnpm

# Run the full pipeline:
cargo xtask verify
```

## Composite hashing algorithm

Each package's composite hash covers:
```
blake3(name + version + integrity + sorted(dep_name + composite(dep) for dep in resolved_deps))
```

Computed bottom-up with Tarjan's SCC for cycle handling. Packages in a cycle get the same hash (their identity data is hashed together, sorted by name for determinism).
