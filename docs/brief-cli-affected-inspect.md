# Brief: `filescope affected` (complete) + `filescope inspect` (new)

## Context

`crates/cli` currently implements only a partial `affected` command: discovery and lockfile
diffing work, but the import graph is never built and no affected-set computation happens.
The output is a raw JSON blob that does not follow the contract defined in `tech-strategy.md`.
`filescope inspect` does not exist.

All other CLI commands (`graph`, `diagnostics`, `cache`) are deferred —
see the `[TODO]` markers in `docs/tech-strategy.md`.

---

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | `WorkspaceTopology` construction | Extract a shared helper used by both CLI and napi |
| 2 | VFS | Thread `&dyn Vfs` through `build_graph` for testability |
| 3 | Exit code on partial parse errors | Exit 0 by default; add `--strict` flag for exit 1 on any error |
| 4 | `--explain` chain depth | Full chain by default; add `--explain-depth <n>` to cap |

---

## 1 — JSON output envelope (prerequisite)

Every command must return:

```json
{
  "ok": true,
  "data": { ... },
  "errors": [],
  "timing": { "totalMs": 42, "parseMs": 10, "resolveMs": 8, "graphMs": 24 }
}
```

A single `CliResponse<T>` type (generic over the `data` payload) lives in
`crates/cli/src/output.rs` and is serialised via `serde_json`. All existing and new
commands use it. Errors follow the structured diagnostic format from `tech-strategy.md`
(`file`, `line`, `column`, `code`, `message`, `help`).

---

## 2 — Shared `WorkspaceTopology` helper

`WorkspaceTopology` construction is currently duplicated inside the napi layer. It must be
extracted into `filescope_core` (or a new `filescope_workspace` crate if the logic grows)
so both CLI and napi share exactly one implementation.

```rust
// filescope_core::workspace (or filescope_workspace)
pub fn discover_topology(root: &Path, vfs: &dyn Vfs) -> Result<WorkspaceTopology, WorkspaceError>;
```

Both the CLI `build_graph` helper and the napi `buildGraph` binding call
`discover_topology`; neither duplicates the logic.

---

## 3 — Shared graph-build helper

Both `affected` and `inspect` need the same graph construction sequence. This lives in
`crates/cli/src/graph_builder.rs` and is the single entry point for any command that
needs a built graph.

The `vfs` parameter makes the helper unit-testable without touching disk — tests pass a
`MemVfs` backed by in-memory fixture files.

```rust
pub struct GraphInput {
    pub result: GraphBuildResult,
    pub root: PathBuf,
    pub timing: GraphTiming,
}

pub struct GraphTiming {
    pub parse_ms: u64,
    pub resolve_ms: u64,
    pub graph_ms: u64,
}

/// Discover (or accept explicit) source files, build the import graph, and
/// return the result with timing breakdown.
///
/// `vfs` is injected so tests can supply an in-memory filesystem.
pub fn build_graph(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    vfs: &dyn Vfs,
) -> Result<GraphInput, CliError>;
```

Internally this runs:
1. Discovery via `GitSourceDiscovery` or `ExplicitSources`.
2. `discover_topology(root, vfs)` — shared helper from decision 1.
3. `FactsPipelineBuilder::new().build(&files, root, &topology, vfs)`.

---

## 4 — `filescope affected` (complete)

### Current state

- Discovery (`GitSourceDiscovery` / `ExplicitSources`) — works.
- Lockfile diff (`--lockfile-old/new`, `--lockfile-diff`) — works.
- Graph build — **absent**.
- Affected-set computation — **absent**.
- JSON envelope — **absent**.

### Target behaviour

```
filescope affected [--base <ref>] [--files <file>...] [--changed <file>...]
                   [--lockfile-*] [--explain [--explain-depth <n>]] [--strict]
```

1. Run discovery (existing logic).
2. Call `build_graph(root, files_override, base_ref, vfs)`.
3. Resolve changed file paths to `FileId`s via the interner.
4. Compute `AffectedSet::compute_with_deps(changed_ids, changed_packages, &graph)`.
5. Serialise and print the JSON envelope.

Default output under `data`:

```json
{
  "files": ["src/a.ts", "src/b.ts"],
  "testFiles": ["src/a.test.ts"],
  "changedFiles": ["src/a.ts"],
  "changedPackages": [],
  "nodeCount": 42,
  "edgeCount": 87
}
```

All paths are git-root-relative.

### Flags

| Flag | Behaviour |
|------|-----------|
| `--base <ref>` | Change detection via `git diff <ref>...HEAD` |
| `--files <file>...` | Skip discovery; use explicit source list |
| `--changed <file>...` | Skip change detection; use explicit changed list |
| `--lockfile-old` / `--lockfile-new` | Explicit lockfile pair diff |
| `--lockfile-diff` | Diff current lockfile against `git show HEAD:<path>` |
| `--explain` | Include full import-chain rationale per affected file |
| `--explain-depth <n>` | Cap the `via` chain to `n` hops (requires `--explain`) |
| `--strict` | Exit 1 if the `errors` array is non-empty (default: exit 0) |

### Exit codes

| Code | Meaning |
|------|---------|
| 0 | Success (affected set computed, errors reported in envelope if any) |
| 1 | Hard failure (graph could not be constructed at all) OR `--strict` + non-empty errors |

### `--explain` variant

When `--explain` is passed, each entry in `data.files` becomes an object annotated with
the full import chain from the changed seed to this file.

```json
{
  "files": [
    {
      "path": "src/a.ts",
      "reason": "changed"
    },
    {
      "path": "src/b.ts",
      "reason": "imports",
      "via": ["src/a.ts"]
    },
    {
      "path": "src/c.ts",
      "reason": "imports",
      "via": ["src/a.ts", "src/b.ts"]
    },
    {
      "path": "src/c.test.ts",
      "reason": "imports",
      "via": ["src/a.ts", "src/b.ts", "src/c.ts"]
    },
    {
      "path": "src/d.ts",
      "reason": "package",
      "via": ["lodash"]
    }
  ],
  "testFiles": ["src/c.test.ts"],
  "changedFiles": ["src/a.ts"],
  "changedPackages": ["lodash"],
  "nodeCount": 42,
  "edgeCount": 87
}
```

`reason` values:
- `"changed"` — file is directly in the changed set. No `via` field.
- `"imports"` — file transitively imports a changed file. `via` is the **full ordered
  chain** from the changed seed to this file's immediate importer, shortest path.
  For `--explain-depth <n>`, `via` is truncated to the last `n` entries (the `n` closest
  hops to this file), keeping the most actionable context.
- `"package"` — file imports a changed external package. `via` contains the package name.

**BFS change:** `AffectedSet` is extended (or a parallel explain-aware BFS runs in the
CLI layer) to record the full predecessor path for each visited node:

```rust
// HashMap<FileId, Vec<FileId>> — full chain from seed to predecessor
type ExplainMap = HashMap<FileId, Vec<FileId>>;
```

Each BFS step appends the current node's path + the new hop. Because BFS visits nodes
in shortest-path order, the first path recorded for each node is always the shortest.

---

## 5 — `filescope inspect <file>`

### Target behaviour

```
filescope inspect <file> [--strict]
```

Accepts a single git-root-relative file path. Calls `build_graph`, looks up the file
node, and returns its edges.

Output under `data`:

```json
{
  "path": "src/components/Button.tsx",
  "isTestFile": false,
  "imports": [
    { "path": "src/utils/cx.ts", "kind": "Resolved", "symbols": ["cx"] },
    { "path": "src/theme.ts",    "kind": "Resolved", "symbols": [] }
  ],
  "importedBy": [
    { "path": "src/components/index.ts" },
    { "path": "src/pages/Home.tsx" }
  ]
}
```

`kind` maps to `EdgeKind` variants: `Resolved`, `Unresolved`, `TypeOnly`, `Dynamic`,
`SideEffect`. `symbols` contains interned symbol names resolved via `Interner`.

`--strict` applies the same exit-code semantics as in `affected`.

If the file is not found in the graph, the command returns `ok: false` with a
`FILE_NOT_FOUND` error (exit 1 regardless of `--strict`).

### Integration points

```rust
let node = result.graph.node(file_id);          // FileNode { path, is_test_file, … }
let fwd  = result.graph.imports(file_id);        // &[FileEdge] — forward
let rev  = result.graph.imported_by(file_id);    // &[FileEdge] — reverse
let name = result.interner.resolve(symbol_id);   // &str
```

---

## 6 — Test strategy

Tests run via `std::process::Command` against a small in-memory fixture workspace.
For unit-level tests of `build_graph`, inject a `MemVfs` populated with fixture files
to avoid any disk I/O.

### `affected` tests (`crates/cli/tests/affected_cli_tests.rs`)

| Scenario | Assertion |
|----------|-----------|
| No `--base`, no `--changed` | `data.changedFiles` is empty; `data.files` equals all discovered files |
| `--changed a.ts`, `a.ts` imported by `b.ts` | `data.files` includes both; `data.testFiles` includes test files importing `a.ts` |
| `--files` override | only listed files appear in `data.files` |
| Lockfile diff propagates to importer | `data.files` includes the file that imports the changed package |
| Partial parse error, no `--strict` | exit 0; `errors` non-empty; `data` still present |
| Partial parse error, `--strict` | exit 1 |
| Hard failure (no files) | `ok: false`, exit 1 |
| JSON envelope always present | `ok`, `data`, `errors`, `timing` keys always present |
| `--explain`, directly changed file | entry has `reason: "changed"`, no `via` |
| `--explain`, one-hop dependent | `via` is `["src/a.ts"]` |
| `--explain`, two-hop dependent | `via` is `["src/a.ts", "src/b.ts"]` |
| `--explain`, package-triggered | `reason: "package"`, `via` is `["lodash"]` |
| `--explain --explain-depth 1` | `via` truncated to last 1 entry regardless of chain length |

### `inspect` tests (`crates/cli/tests/inspect_cli_tests.rs`)

| Scenario | Assertion |
|----------|-----------|
| File with known imports | `data.imports` lists correct paths and `kind` values |
| File imported by others | `data.importedBy` lists correct dependents |
| Symbol-level import | `data.imports[0].symbols` contains the expected name |
| Type-only import | edge appears with `kind: "TypeOnly"` |
| Unknown file | `ok: false`, `errors[0].code == "FILE_NOT_FOUND"`, exit 1 |
| Parse errors present, no `--strict` | exit 0; `errors` non-empty |
| Parse errors present, `--strict` | exit 1 |
