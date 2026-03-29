# TypeScript type checker oracle for integration tests

## Context

Filescope builds its own import graph using tree-sitter parsing + custom TypeScript resolver. We need to validate that this graph matches what TypeScript's actual compiler would produce. The oracle uses `tsc`'s module resolution as ground truth, compares both import graph edges and affected sets, and hard-fails on mismatch.

## Approach

1. **Deno oracle script** (`tools/tsc-oracle.ts`) — uses the TypeScript compiler API (`ts.resolveModuleName()`) to build an import graph from the same file set, then computes affected sets via BFS on reverse edges. Outputs JSON to stdout.

2. **Refactor `suite.rs`** — extract graph building into a reusable `build_repo_graph()` so both the standard suite assertions and the oracle comparison can share the same build without duplicating work.

3. **Oracle comparison in `check_repo.rs`** — after running standard suite assertions, spawns the Deno oracle, parses its output, and compares edges + affected sets against filescope's graph.

## Oracle script design (`tools/tsc-oracle.ts`)

```
Usage: deno run --allow-read --allow-env tools/tsc-oracle.ts \
  --root /path/to/repo --changed relative/file.ts [--exclude-prefix crates/]
```

Steps:
1. Collect `.ts` files matching filescope's logic (skip `node_modules`, `dist`, `.git`, `.d.ts`, `.tsx`)
2. For each file, find nearest `tsconfig.json` (walk up dirs, cache per directory)
3. Parse import specifiers from AST: `ImportDeclaration`, `ExportDeclaration` with `moduleSpecifier`, `CallExpression` with `import()`
4. Resolve each specifier via `ts.resolveModuleName(specifier, file, compilerOptions, ts.sys)`
5. Build forward adjacency list (only edges to files in the collected set)
6. Build reverse adjacency list
7. BFS from changed file over reverse edges → affected set
8. Output JSON:

```json
{
  "edges": { "src/a.ts": ["src/b.ts", "src/c.ts"], ... },
  "affected": ["src/a.ts", "src/b.ts", ...],
  "files": ["src/a.ts", "src/b.ts", "src/c.ts", ...]
}
```

All paths are relative to repo root. External/node_modules imports are excluded.

## Changes

### 1. New file: `tools/tsc-oracle.ts`
Deno script as described above. Key deps: `npm:typescript@5`.

### 2. Refactor `crates/integration-tests/src/suite.rs`

Extract graph building into a reusable struct + function:

```rust
/// Output of the graph build phase, consumed by assertion steps and oracle comparison.
pub struct RepoBuildOutput {
    pub files: Vec<PathBuf>,
    pub result: GraphBuildResult,
    pub package_count: usize,
    pub elapsed: Duration,
}

/// Builds the import graph for a repo fixture. Shared by standard suite and oracle.
pub fn build_repo_graph(fixture: &RepoFixture, spec: &RepoSpec) -> RepoBuildOutput { ... }

/// Runs the 5-step assertions on a pre-built graph.
pub fn assert_standard_suite(fixture: &RepoFixture, spec: &RepoSpec, output: &RepoBuildOutput) { ... }

/// Existing entry point — delegates to build + assert.
pub fn run_standard_suite(fixture: &RepoFixture, spec: &RepoSpec) {
    let output = build_repo_graph(fixture, spec);
    assert_standard_suite(fixture, spec, &output);
}
```

### 3. Modify `crates/xtask/src/check_repo.rs`

After standard suite, add oracle comparison:

1. Extract filescope's edges from `RepoBuildOutput` → `HashMap<String, BTreeSet<String>>` (relative paths)
2. Extract filescope's affected set → `BTreeSet<String>`
3. Spawn `deno run --allow-read --allow-env tools/tsc-oracle.ts --root <path> --changed <file> [--exclude-prefix ...]`
4. Parse oracle JSON output
5. Compare edges:
   - Report edges in filescope but not oracle (extra)
   - Report edges in oracle but not filescope (missing) — **hard fail**
6. Compare affected sets:
   - Report files in filescope but not oracle (extra — OK, conservative)
   - Report files in oracle but not filescope (missing — **hard fail**)

Edge comparison is diagnostic; affected set missing files are the hard failure.

### 4. No changes to `oss_repos.rs` tests

The existing `#[ignore]` tests continue using `run_standard_suite` (which still works unchanged). The oracle comparison is accessible via `cargo xtask check-repo`.

## Files to modify
- `tools/tsc-oracle.ts` — **new**, Deno oracle script
- `crates/integration-tests/src/suite.rs` — extract `build_repo_graph` + `assert_standard_suite`
- `crates/xtask/src/check_repo.rs` — add oracle comparison after standard suite

## Verification

```bash
# 1. Unit test: oracle script produces valid JSON on a small fixture
deno run --allow-read --allow-env tools/tsc-oracle.ts \
  --root tests/.repo-cache/effect-ts \
  --changed packages/effect/src/index.ts | jq .

# 2. Full check-repo with oracle
cargo xtask check-repo \
  --url https://github.com/Effect-TS/effect \
  --changed-file packages/effect/src/index.ts \
  --min-packages 10 --max-affected-fraction 0.99

# 3. xtask builds cleanly
cargo xtask verify
```
