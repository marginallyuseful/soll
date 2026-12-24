# Deleted files in `soll affected`

The graph builds from the head tree, so a deleted path has no node and an import of it has no edge. `soll affected` restores each deleted changed path for the build. The code is in `crates/graph/src/cached_builder.rs` (`restore_deleted_paths`), `crates/graph/src/restored_paths_vfs.rs` and `crates/discovery/src/revision_tree.rs`.

## Mechanism

1. A candidate is a path of `--changed`, or a path of the `--base` diff. It is deleted when the working tree has nothing at it.
2. The candidate joins the file list and the file set. A file system view reads its content at the base revision (`--base`), or when there is no `--base`, for each path at `HEAD` and then at the merge base with the default branch, where the first revision that has the file gives the content. It reads empty when no revision has the file (`restore_contents`). The view also lists the path and its parent directories.
3. Every resolver, the topology, the workspace links, the Python import roots, the read-input reducers and the directory dependencies see the file as they did at the base. No code matches specifiers.
4. The caller treats each restored path as changed with no symbol pruning through it (the `dirty` argument of `AffectedSet::compute_with_deps_overlaid`) and leaves it out of `files`.

A build with restored paths reads no graph cache, resolution cache, topology or interner of the manifest, and writes no manifest. Its file set is not that of a commit.

## Fail closed

- With no `--base`, a README or docs file that a pull request branch deleted has its content at the merge base, so a run with `--changed README.md` exits 0 and selects nothing. In a repository with one branch, the merge base is `HEAD` and the path has no content. The default branch is the local `main`, the branch that `refs/remotes/origin/HEAD` names, `origin/main`, `origin/master` or the local `master`, in this order. A linked worktree reads these refs from its common git directory, so a detached checkout with only `origin/main` and a linked worktree find the merge base.
- No content at the revision: the exports are unknown. Every importer is selected, and `warnings` has `DELETED_FILE_NOT_IN_REVISION`.
- No content and no importer and no directory reader: the path is unresolved, and the exit code is 1 with or without `--strict`. When no other changed path resolves, the output is the error envelope (`ok` false, `data` null, `CHANGED_FILE_NOT_IN_GRAPH`). When another changed path resolves, the output keeps its selection in `data`, with `ok` false and the error `CHANGED_FILE_NOT_IN_GRAPH` for the unresolved path. With `--format bazel-labels` the message goes to stderr and the exit code is 1. A caller cannot read the result as nothing affected. Pass `--base` with a revision that has the file to select its importers.
- `--plugin` and `affected pytest` restore nothing. The pytest projection reads a changed path without a node as `deletedFile` and runs everything.

## napi and jni

`soll-napi` and `soll-jni` build the graph before they get the changed paths. `getAffectedFiles` and the test query find the changed paths that have no node and are gone from the working tree (`unknown_deleted_paths`). They rebuild the graph with those paths restored and select as `soll affected` does. Each path reads at `HEAD`, then at the merge base with the default branch (`restore_contents`).

- napi rebuilds with `CachedGraphBuilder` and the live file set (the discovered files with the changes of `rebuild`). It then replays the calls of `addEdge`, `removeEdge` and `enable` in order, so the rebuilt graph has the edges that the live graph has.
- jni rebuilds with the file list of `buildGraph` and `RestoredPathsVfs`.
- A path with no file, no content, no importer and no directory reader selects every file of the graph. napi adds the diagnostic `CHANGED_FILE_NOT_IN_GRAPH`. jni selects every test of the list.
- A changed path that exists on disk and has no node is still dropped.

napi tests do not link with `cargo test`. `crates/napi/tests/deleted_files.node.test.mjs` loads the built `.node` file: copy `libsoll_napi.so` to a `.node` file and run `SOLL_NODE=<file> node --test crates/napi/tests/deleted_files.node.test.mjs`.

## Not covered

- The jni rebuild at query time reads the real file system and the real git repository, whatever file system view `build` got. A deleted path in a repository that git cannot open has no content, so every importer is selected.
- The napi `Soll` constructor passes no base ref, so the restore reads `HEAD` or the merge base only.

## Tests

`crates/cli/tests/deleted_files_affected_tests.rs`, `crates/jni/tests/deleted_files_tests.rs` and `crates/napi/tests/deleted_files.node.test.mjs`.
