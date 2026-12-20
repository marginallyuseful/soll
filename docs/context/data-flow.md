# Data Flow

## Pipeline

```
git index/diff → discovery → parser → facts → resolver → graph → affected-set
                                                            ↕
                                                          store (LMDB at .git/soll/)
```

## Stages

1. **Discovery** (`soll-discovery`) — reads git index (`.git/index`) for tracked files, runs `git diff --name-only` for changed files. Produces `SourceSnapshot` containing all files + optional change set. Modes: `GitTracked` (CI), `GitAll` (local + dirty), `Auto` (detect).

2. **Parser** (`soll-parser`) — tree-sitter parses each file into `Import`/`Export`/`ReExport` declarations. TS/TSX, Rust, Kotlin use tree-sitter grammars. PHP uses a custom byte-level lexer. GitHub Actions uses YAML parsing of `uses:` declarations.

3. **Facts** (`soll-facts`) — wraps parser output + content hash into `FileFact` per file. Batch-parallel via rayon. Content hash enables skip-if-unchanged in incremental mode.

4. **Resolver** (`soll-resolver`) — converts import specifiers to concrete file paths. TS: extension probing, `package.json` exports, tsconfig paths, workspace protocols. Rust: `mod`/`use`/`pub use` declarations, Cargo workspace topology. Unresolvable → file-level fallback edge + diagnostic.

5. **Graph** (`soll-graph`) — assembles `ImportGraph` DAG via reducer pipeline. Nodes = files, edges = symbol-level or file-level imports. Cycle detection (hard error). Affected-set = full transitive closure from changed files (BFS, no depth cutoff).

6. **Store** (`soll-store`) — persists `CachedFileFact` and graph edges in LMDB via `heed` (embedded KV store at `.git/soll/blobs/`). Keys are content-hash-based. Only re-parses files whose hash changed. Pack format (zstd) for CI cache seeding.

## Path convention

All `FileId` values use **forward-slash, git-root-relative paths** throughout every stage. Computed once at discovery time in `SourceSnapshot.all_files_relative`, reused downstream. `FileId::debug_assert_relative()` fires in debug builds on absolute paths (zero-cost in release).

## Incremental behavior

- Content hash per file → skip parse if unchanged
- Cached edges in store → skip resolution if unchanged
- Only re-process files with new hashes
- One mmap + one parse + arena alloc per changed file (steady-state budget)

## Cache validity rule

A cache read that does not hash the file (tier 1 by path, the graph cache) and every cache write that other runs will trust (the manifest, the OID snapshot) must first show that the working tree equals the commit state it names:

- the index OID of the path equals the stored snapshot, and the snapshot was written for a commit whose tree differs from HEAD only in the paths that the validator marks as changed;
- the stat of the file (lstat) equals the stat in the index; `scan_working_tree` stats each index entry before the build for tier 1 and the graph cache, and again after the parse for the manifest write and the OID snapshot, so a file edited during the build never counts as clean;
- an entry whose mtime second equals the mtime second of the index file is racily clean (an entry newer than the index is not hashed, so an index older than its files costs nothing): `scan_working_tree` hashes its content and compares the hash with the index OID, and the entry is dirty when they differ;
- the path is not in the diff between the manifest commit and HEAD;
- one fingerprint, `effective_fingerprint`, is used for the manifest write, the manifest lookup and the blob comparison.

A path that fails any of these is read and hashed. A manifest or snapshot is written only when no tracked file fails them.

A tracked path whose stat differs from the index, or whose index OID differs from HEAD, is read from the working tree and not from the HEAD pack. The cached workspace topology is not used while any such path exists.

Every structure that a run derives from the HEAD tree or from the manifest of HEAD (directory answers, resolution entries, the extension index, the interner seed, the topology) must be checked against the discovered files or rebuilt while a dirty path exists. A directory with a dirty path is answered and listed from the working tree.

## Cache key rule

A cache answer must equal the answer of a fresh build. Each cache key covers every input that its builder reads:

- the graph cache key covers HEAD, the file set, the config hash, the soll source hash and the bytes of each plugin snapshot that a graph reducer of the composed pipeline lists in `GraphReducer::input_snapshots`;
- a graph reducer that reads a plugin snapshot lists its name in `input_snapshots`, and `Pipeline::input_snapshots` collects the names for the key;
- a reducer that reads a new file adds that file to the key of every cache that stores its output;
- a graph cache hit returns the same `content_hashes` as the build that wrote it;
- a persisted encoding writes every field in every case, because postcard decodes by position.

`crates/cli/tests/cache_equals_fresh_tests.rs` checks the class: random edit sequences, and after each step the warm `soll affected` result equals the result of `--no-cache` on a copy of the repository without the cache directories. An edit of an import, `package.json` or `tsconfig.json` is left unstaged, staged or committed.

## Phase timing rule

Every step of `soll affected` that can take more than 1 percent of the wall time has its own field in `timing.phases`, so `unaccountedUs` stays under 5 percent of `wallUs` in the first run after a commit and in a warm graph cache hit. A new step in `CachedGraphBuilder::build` adds its field in the same commit. A speed change counts only when the wall time of the same run drops; moving work into an untimed stretch is not a gain.

## Output contract (CLI)

With `tsconfig-paths` on, an import of a workspace package that resolves to no file has an Unresolved edge to the node `<package dir>/package.json`. That node is not a source file. It can appear in the `files` of `soll affected` and in the `nodes` and `edges` of `soll inspect`. Consumers that run only source files must filter it by path.

```json
{
  "ok": true,
  "data": { /* command-specific */ },
  "errors": [{ "file", "line", "column", "code", "message", "help" }],
  "timing": { "totalMs", "parseMs", "resolveMs", "graphMs" }
}
```
