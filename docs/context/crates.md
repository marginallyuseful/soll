# Crates

## Dependency graph

```
core  ←── discovery ←── facts ←── resolver ←── graph ←── cli
  │         ↑              ↑                      ↑        ↑
  │      git-index     parser                   store    cli_inspect
  │      git-odb     jest-config                          plugin
  │      watchman    vitest-config                        lockfile
  │                                                       napi, jni
  └── (no deps on other workspace crates)
```

`core` is the root dependency. `store` is intentionally independent of `core` for schema stability.

## Per-crate detail

### core (`soll-core`)

Shared types used by every other crate. No workspace dependencies.

| Area | Types |
|------|-------|
| Identifiers | `FileId`, `SymbolId`, `ModuleSpecifier` — wrap `InternId` for O(1) equality |
| Paths | `RootRelativePath` — portable, git-root-relative, forward-slash |
| Errors | `Diagnostic`, `DiagnosticBag`, `ErrorCode`, `Span`, `LineColumn` |
| Interning | `Interner`, `ConcurrentInterner` — string dedup for paths/symbols/specifiers |
| Filesystem | `Vfs` trait, `OsFs` (prod), `MemoryFs` (tests) |
| Workspace | `WorkspaceTopology`, `WorkspacePackage`, `WorkspaceDiscovery` |
| Config | `SollConfig` — parsed from `soll.toml` |
| Classification | `Language`, `FileCategory`, `DataLanguage`, `FactSelector` |
| Metadata | `Annotation` — typed metadata bags for graph nodes |

Key modules: `ids.rs`, `interner.rs`, `path.rs`, `error.rs`, `config.rs`, `workspace.rs`, `category.rs`, `vfs.rs`, `selector.rs`, `annotations.rs`, `symbol_flow.rs`, `gha.rs`.

### discovery (`soll-discovery`)

File listing + change detection. Deps: core, git-index, git-odb, watchman.

| Type | Role |
|------|------|
| `SourceSnapshot` | All discovered files + optional changed set |
| `DiscoveryMode` | Auto, GitTracked, GitAll, Explicit |
| `SourceDiscovery` trait | Swappable backends |
| `GitSourceDiscovery` | Primary impl — git index + watcher |

Sub-second for 50k+ files (reads git index, not disk traversal).

### parser (`soll-parser`)

Language-specific import/export parsing. Deps: core.

| Type | Role |
|------|------|
| `Import`, `Export`, `ReExport` | Parsed declaration types |
| `SourceFile` | Aggregate of all imports/exports in one file |

Supported: TS/TSX (tree-sitter, ESM only), Rust (tree-sitter), Kotlin (tree-sitter-kotlin-ng), PHP (custom lexer), GitHub Actions (YAML `uses:`).

TS grammar: git submodule at `vendor/tree-sitter-typescript/` (fork: `marionebl/tree-sitter-typescript:master`). Path dependency in parser's Cargo.toml.

### facts (`soll-facts`)

Per-file fact extraction + hashing. Deps: core, parser, store, git-index, jest-config, vitest-config.

| Type | Role |
|------|------|
| `FileFact` | Imports, exports, re-exports, content hash per file |
| `FactHash`, `ContentHash` | SHA-256 or xxHash for change detection |
| `FactsMap` | `HashMap<FileId, FileFact>` |

Batch-parallel via rayon. Also uses oxc for some extraction paths.

### resolver (`soll-resolver`)

Import specifier → file path. Deps: core, discovery, facts, parser, lockfile.

**TypeScript resolution chain:** extension probing (`.ts`/`.tsx`/`.d.ts`/`.js`/`.jsx`/`index.*`) → `package.json` exports (conditional, subpath, wildcards) → `main` fallback → tsconfig `paths`/`baseUrl`/project refs → workspace protocols (`workspace:*`/`^`/`~`).

**Rust resolution:** `mod` declarations (edition 2015/2018+) → `use` paths (`crate::`/`super::`/`self::`) → external crates via Cargo.toml → workspace topology → `#[path]` overrides.

Wildcard re-exports resolved recursively. Unresolvable → file-level edge + diagnostic.

### graph (`soll-graph`)

DAG + affected-set. Deps: core, discovery, facts, parser, resolver, store, git-index, jest-config, vitest-config.

| Type | Role |
|------|------|
| `ImportGraph` | Nodes (files) + edges (imports) + metadata |
| `FileNode`, `FileEdge`, `EdgeKind` | Graph primitives |
| `ExternalNode` | Unresolvable/external packages |
| `AffectedSet` | Files, tests, entry-points affected by changes |
| `BaseGraphBuilder` | Constructs base graph (nodes, no edges) |
| Reducer pipeline | Composable specifier → graph → enrichment passes |

Cycle detection: hard error with full path. Affected-set: full transitive closure (no depth cutoff).

### store (`soll-store`)

Persisted KV cache. No dependency on core (schema independence). Uses redb, postcard, zstd.

| Type | Role |
|------|------|
| `GitCache` | Cache lifecycle orchestrator |
| `CachedFileFact` | On-disk serialized FileFact |
| `Manifest` | Index of facts per git commit |
| `Pack` | Bulk format for CI seeding (zstd-compressed) |

Located at `.git/soll/` (shared across worktrees). GC: age-based + reachability.

### git-index (`soll-git-index`)

Zero-dep git index (`.git/index`) parser. Deps: bstr, rustc-hash only.

### git-odb (`soll-git-odb`)

Read-only git object database. Deps: flate2, memmap2 only.

### watchman (`soll-watchman`)

Watchman socket client for file change detection. Deps: serde, serde_json.

### lockfile (`soll-lockfile`)

Lockfile parsing + dependency diffing. Deps: core, blake3. Supports npm, yarn, pnpm lockfiles.

### strip (`soll-strip`)

Strip non-essential edits (trivia, formatter noise, optionally comments) between two versions of a TS/TSX file. Deps: core, tree-sitter, tree-sitter-typescript. Backs the `soll strip` CLI subcommand.

| Type | Role |
|------|------|
| `strip()` | Top-level entry point — takes before/after bytes + options, returns the reconstructed file |
| `StripOptions` | Per-invocation options (language + strip-comments toggle) |
| `StripOutput` | Reconstructed bytes + essential/total byte counts |
| `Language` | Enum: `Typescript`, `Tsx`. Seam for future Rust / Kotlin / PHP support |

### plugin (`soll-plugin`)

Extension point for tool adapters. Deps: core, facts, graph, lockfile.

`Plugin` trait: register, discover tests, override entry points.

### cli (`soll-cli`)

User-facing binary. Deps: most workspace crates.

Commands: `soll affected --base <ref>`, `soll inspect <file>`, `soll diagnostics`, `soll cache [status|clear]`. JSON output by default, `--format=pretty` for human-readable.

### cli_inspect (`soll-cli-inspect`)

Single-file inspection (reusable by CLI and napi). Returns `InspectResult` with imports, exports, importedBy.

### napi (`soll-napi`)

napi-rs bindings published as `@soll/native`. Platform-specific binaries.

```
buildGraph(rootDir, options?) → Graph
getAffectedFiles(graph, changedFiles?) → AffectedSet
getAffectedTests(graph, changedFiles?, testFiles?) → string[]
getAffectedEntryPoints(graph, changedFiles?, entryPoints?) → string[]
explainAffected(graph, changedFiles?, targetFile?) → Explanation
```

All paths are git-root-relative. `buildGraph(rootDir)` auto-discovers via git.

### jni (`soll-jni`)

JNI bindings for Kotlin/JVM. Deps: core, discovery, graph, plugin, resolver, store.

### xtask

Dev tasks. Commands: `cargo xtask verify`, `cargo xtask task [start|done]`, `cargo xtask plan [list|create]`, `cargo xtask check-repo <path>`.

### nextest-soll

Wraps `cargo nextest run` filtered to affected tests. `--base <ref>`, `--exclude <crate>`.

### integration-tests

Cross-crate scenario tests against real OSS repos. Covers parser, resolver, graph, affected-set. Shared fixtures + helpers.

### jest-config / vitest-config

Parse jest.config.js / vitest.config.ts for test file patterns. Used by facts crate for test classification. Both use oxc parser.
