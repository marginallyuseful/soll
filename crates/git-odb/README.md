# filescope-git-odb

Minimal read-only git object database for FileScope. Reads loose objects,
pack files (including delta resolution), resolves refs, diffs two trees by
path, and computes merge-bases. Zero dependencies on gix or the git CLI at
runtime.

## Why this crate exists

FileScope needs to know which files changed between two commits so it can
scope tests, lint, and builds to only affected files. Previously this was
done by shelling out to `git` or using the `gix` crate. This crate replaces
both with a minimal, dependency-light implementation that reads only what
FileScope needs from the git object database.

## Where it sits in the architecture

```
discovery  -->  git-odb  (reads .git/ directly)
```

The discovery crate calls into `git-odb` to resolve refs and diff trees.
No other crate depends on `git-odb`.

## How to use it

```rust
use filescope_git_odb::GitOdb;

let odb = GitOdb::open(repo_root).expect("not a git repo");

// Resolve a ref
let oid = odb.resolve_ref("HEAD").unwrap();

// Diff two commits
let changed = odb.diff_tree_paths(&base_oid, &head_oid).unwrap();

// Find merge-base
let mb = odb.merge_base(&oid_a, &oid_b);
```

## How to develop

```bash
cargo nextest run -p filescope-git-odb
cargo clippy -p filescope-git-odb -- -D warnings
```

Integration tests create temporary git repos via `git init` + `git commit`
in `tempfile::TempDir` directories.
