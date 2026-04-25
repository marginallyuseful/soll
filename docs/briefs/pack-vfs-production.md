# Pack VFS Production

**Date:** 2026-04-25
**Status:** Implemented
**Predecessor:** Pack VFS Experiment (3x improvement on cold-cache reads)

## Context

The pack VFS experiment validated that reading file content from git pack files
(mmap'd, no per-file syscalls) instead of the working tree yields a ~3x
improvement in cold-cache `parse_parallel_ms`. The experiment was gated behind
`--experimental-pack-reads` and only optimised `read_to_string`/`read`.

## Changes

Three additional syscall-heavy `Vfs` methods were optimised, and the feature
was promoted to the default code path.

### 1. `is_file()` via OID map membership

If a path maps to a blob OID at HEAD, `is_file` returns `true` without a stat
syscall. This benefits the extension probing hot path when the `ExtensionIndex`
is unavailable (first build, no manifest cache). Untracked files still fall
through to `OsFs`.

### 2. `file_size()` via `read_object_size`

New `GitOdb::read_object_size()` method reads decompressed blob size:

- **Pack base objects (types 1-4):** O(1) varint read from the pack header.
  No zlib decompression at all.
- **Pack delta objects (OFS_DELTA, REF_DELTA):** Decompresses the delta
  instruction stream (typically small) and reads the target_size varint.
  The base object is not reconstructed.
- **Loose objects:** Full decompression but only the header is parsed.

This eliminates one stat syscall per tracked file in the facts extraction
pipeline (`extract.rs:141` size check before parse).

### 3. `is_dir()` via pre-computed directory set

A `HashSet<String>` of all directory paths containing tracked files is built
at `GitPackVfs::from_head()` time from the OID map keys. `is_dir` checks this
set before falling back to `OsFs`. Benefits workspace discovery (gradle, maven,
cargo, composer).

### 4. Default activation

Removed `--experimental-pack-reads` CLI flag. `GitPackVfs::from_head()` is
now called unconditionally, falling back to `OsFs` when:

- Not a git repo
- HEAD cannot be resolved (empty repo)
- Tree walk fails (corrupt objects)
- Shallow/partial clone without pack data

## Files changed

- `crates/git-odb/src/loose.rs` — `read_loose_object_size()`
- `crates/git-odb/src/pack.rs` — `read_pack_object_size()`, `read_delta_target_size()`, `read_object_size_from_packs()`
- `crates/git-odb/src/odb.rs` — `GitOdb::read_object_size()`
- `crates/discovery/src/pack_vfs.rs` — `dirs` field, `build_dir_set()`, optimised `is_file`/`is_dir`/`file_size`
- `crates/cli/src/main.rs` — removed experimental flag, pack VFS always constructed
