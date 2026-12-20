# soll-git-index

Zero-dependency, allocation-minimal parser for the Git index (`.git/index`) binary format.

## Why this crate exists

Soll needs fast, incremental invalidation of its parse cache. Git's index file already
contains per-entry `mtime` and `size` fields — the same data `git status` uses to detect
changes without hashing every file. Reading this data directly is orders of magnitude faster
than `stat(2)`-ing every tracked file individually, and far faster than shelling out to `git`.

This crate parses the binary index format (v2, v3, v4) into a flat list of `IndexEntry`
values, each carrying the path, the 20-byte OID, and the stat fields needed for cache
validation. It has no opinion about what you do with those entries.

## Architecture position

```
discovery/ ──► git-index  (reads .git/index directly)
                   │
                   └──► graph/ cache invalidation
```

`git-index` depends only on `bstr` (byte-string utilities), `rustc-hash` and `sha1_smol` (blob OIDs for racy entries). It does **not**
depend on any other soll crate, making it easy to test and reuse in isolation.

## How to use

```rust
use soll_git_index::GitIndex;

let data = std::fs::read(".git/index").unwrap();
if let Some(index) = GitIndex::parse(&data) {
    for entry in index.entries() {
        println!("{} {:?}", entry.path, entry.oid);
    }
}
```

The `GitIndex::parse` call borrows `data` only during construction — the returned `GitIndex`
owns all of its allocations, so you can drop the raw bytes afterwards.

## How to develop

```bash
cargo test -p soll-git-index
cargo nextest run -p soll-git-index
cargo clippy -p soll-git-index -- -D warnings
```

The integration test `parse_real_repo_index` reads the repository's own `.git/index` and
cross-checks the entry count against `git ls-files`. It requires Git to be on `PATH`.
