# Deleted files in `soll affected`

The graph builds from the head tree, so a deleted path has no node and an import of it has no edge. `soll affected` restores each deleted changed path for the build. The code is in `crates/graph/src/cached_builder.rs` (`restore_deleted_paths`), `crates/graph/src/restored_paths_vfs.rs` and `crates/discovery/src/revision_tree.rs`.

## Mechanism

1. A candidate is a path of `--changed`, or a path of the `--base` diff. It is deleted when the working tree has nothing at it.
2. The candidate joins the file list and the file set. A file system view reads its content at the base revision (`--base`, else `HEAD`), or empty when the revision has none. The view also lists the path and its parent directories.
3. Every resolver, the topology, the workspace links, the Python import roots, the read-input reducers and the directory dependencies see the file as they did at the base. No code matches specifiers.
4. The caller treats each restored path as changed with no symbol pruning through it (the `dirty` argument of `AffectedSet::compute_with_deps_overlaid`) and leaves it out of `files`.

A build with restored paths reads no graph cache, resolution cache, topology or interner of the manifest, and writes no manifest. Its file set is not that of a commit.

## Fail closed

- No content at the revision: the exports are unknown. Every importer is selected, and `warnings` has `DELETED_FILE_NOT_IN_REVISION`.
- No content and no importer and no directory reader: the error `changed file not in graph` stays, so that a mistyped path is visible.
- `--plugin` and `affected pytest` restore nothing. The pytest projection reads a changed path without a node as `deletedFile` and runs everything.

## Not covered

- `soll-napi` and `soll-jni` build the graph before they get the changed paths. A deleted path is not in the graph, and `getAffectedFiles` drops it.

## Tests

`crates/cli/tests/deleted_files_affected_tests.rs`.
