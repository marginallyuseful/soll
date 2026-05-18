# Data Flow

## Pipeline

```
git index/diff → discovery → parser → facts → resolver → graph → affected-set
                                                            ↕
                                                          store (segment files at .git/soll/packs/)
```

## Stages

1. **Discovery** (`soll-discovery`) — reads git index (`.git/index`) for tracked files, runs `git diff --name-only` for changed files. Produces `SourceSnapshot` containing all files + optional change set. Modes: `GitTracked` (CI), `GitAll` (local + dirty), `Auto` (detect).

2. **Parser** (`soll-parser`) — tree-sitter parses each file into `Import`/`Export`/`ReExport` declarations. TS/TSX, Rust, Kotlin use tree-sitter grammars. PHP uses a custom byte-level lexer. GitHub Actions uses YAML parsing of `uses:` declarations.

3. **Facts** (`soll-facts`) — wraps parser output + content hash into `FileFact` per file. Batch-parallel via rayon. Content hash enables skip-if-unchanged in incremental mode.

4. **Resolver** (`soll-resolver`) — converts import specifiers to concrete file paths. TS: extension probing, `package.json` exports, tsconfig paths, workspace protocols. Rust: `mod`/`use`/`pub use` declarations, Cargo workspace topology. Unresolvable → file-level fallback edge + diagnostic.

5. **Graph** (`soll-graph`) — assembles `ImportGraph` DAG via reducer pipeline. Nodes = files, edges = symbol-level or file-level imports. Cycle detection (hard error). Affected-set = full transitive closure from changed files (BFS, no depth cutoff).

6. **Store** (`soll-store`) — persists `CachedFileFact` and graph edges in the **segment blob store** at `.git/soll/packs/` (append-only mmap'd segment files, content-addressed by 8-byte hash). Background compaction folds segments back to <= 16 once the threshold is crossed; see `docs/context/blob-store.md`. Only re-parses files whose hash changed. Pack format (zstd) for CI cache seeding.

## Path convention

All `FileId` values use **forward-slash, git-root-relative paths** throughout every stage. Computed once at discovery time in `SourceSnapshot.all_files_relative`, reused downstream. `FileId::debug_assert_relative()` fires in debug builds on absolute paths (zero-cost in release).

## Incremental behavior

- Content hash per file → skip parse if unchanged
- Cached edges in store → skip resolution if unchanged
- Only re-process files with new hashes
- One mmap + one parse + arena alloc per changed file (steady-state budget)

## Output contract (CLI)

```json
{
  "ok": true,
  "data": { /* command-specific */ },
  "errors": [{ "file", "line", "column", "code", "message", "help" }],
  "timing": { "totalMs", "parseMs", "resolveMs", "graphMs" }
}
```
