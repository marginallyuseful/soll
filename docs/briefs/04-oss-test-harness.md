# Feature Brief 04 — OSS Integration Test Harness

## Problem

The integration test layer (Layer 4) has only one target (a private internal monorepo), uses a
manually-cloned path, and cannot be run in CI or by contributors. There is no mechanism to:

- Check out a repo at a pinned commit (reproducibility)
- Reuse clones across test runs (speed)
- Express per-repo expected values (package count, sampled cross-package imports, known
  affected-set sizes)
- Add new repos to the test suite without touching test logic

The existing `crates/integration-tests/tests/target_repo.rs` duplicates filesystem helpers
(`collect_ts_files`, `discover_workspace`) that every OSS repo test would need, and its path
logic (`../../tests/.repo-cache/target-repo`) is hard-coded with no abstraction.

---

## Desired outcome

```bash
# Run the full OSS test suite (all repos)
cargo nextest run -p integration-tests --run-ignored=all

# Run a single repo's suite
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
```

All repos pass all 5 standard assertions. New repos can be added by:

1. Adding a `const` entry to `crates/integration-tests/src/repos.rs`
2. Adding a test function to `crates/integration-tests/tests/oss_repos.rs` that calls
   `run_standard_suite`

---

## Architecture

### Repo harness (`src/harness.rs`)

`RepoFixture` manages a pinned clone of a remote repository:

```rust
pub struct RepoFixture {
    pub name: &'static str,
    pub url: &'static str,
    pub commit: &'static str,
    pub root: PathBuf,
}

impl RepoFixture {
    /// Clones `url` at `commit` to `<workspace-root>/tests/.repo-cache/<name>/`,
    /// or reuses the existing clone if HEAD already matches `commit`.
    pub fn ensure(name: &'static str, url: &'static str, commit: &'static str) -> Self;
}
```

Implementation notes:

- Cache directory: `CARGO_MANIFEST_DIR/../../tests/.repo-cache/<name>/` (resolves to
  `<workspace-root>/tests/.repo-cache/`)
- Uses `git clone --filter=blob:none <url> <dest>` followed by `git checkout <commit>` for
  initial clones (blobless partial clone for speed)
- For existing clones: checks `git rev-parse HEAD`; if mismatched, fetches and checks out the
  pinned commit
- Panics with a clear message if `git` is unavailable or any git command fails
- All integration tests remain `#[ignore]` — run with `--run-ignored=all` only

`RepoSpec` holds the expected values and constraints for a single repository:

```rust
pub struct RepoSpec {
    pub min_packages: usize,
    pub sampled_resolution: Option<(&'static str, &'static str)>,
    pub changed_file_rel: &'static str,
    pub max_affected_fraction: f64,
    pub max_build_secs: u64,
}
```

### Standard test suite (`src/suite.rs`)

`run_standard_suite(fixture, spec)` executes 5 steps against any configured repo:

| Step | Assertion |
|------|-----------|
| 1 | Build graph → zero `ParseError` diagnostics |
| 2 | Workspace discovery → `packages().len() ≥ spec.min_packages` |
| 3 | Cross-package resolution sample (if `sampled_resolution` is `Some`) — edge `from→to` present |
| 4 | Affected-set pruning: `|affected(changed_file)| / |total_files| ≤ max_affected_fraction` |
| 5 | Performance: full graph build ≤ `max_build_secs` seconds |

Steps 3 and 4 are skipped with a warning if the sampler file / changed file is not found in
the graph (rather than failing), to handle repos where file paths shift between commits.

### Repo constants (`src/repos.rs`)

Each entry is a `(&str, &str, &str)` triple: `(name, url, commit)`.

| Const | Repo | What it exercises |
|-------|------|-------------------|
| `EFFECT_TS` | Effect-TS/effect | 35+ pkgs, pnpm `workspace:^`, rich exports, barrel files |
| `TURBOREPO` | vercel/turborepo | Multi-framework, dual ESM/CJS, `workspace:*`, tsconfig inheritance |
| `RADIX_UI` | radix-ui/primitives | 30+ pkgs, tsconfig paths, inter-component deps |
| `TRPC` | trpc/trpc | Type-only cross-package refs, complex exports |
| `SHADCN_UI` | shadcn-ui/ui | Workspace aliases, exports patterns |
| `REACT_ROUTER` | remix-run/react-router | tsconfig path edge cases |

Commits are pinned to `"main"` initially. **Pin them to specific SHAs before merging** by
running:

```bash
git ls-remote https://github.com/Effect-TS/effect HEAD
# → paste the SHA into repos.rs as the commit field
```

---

## File manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/integration-tests/Cargo.toml` | update | Add `[lib]`; move deps from `[dev-dependencies]` to `[dependencies]` |
| `crates/integration-tests/src/lib.rs` | create | Expose `harness`, `repos`, `suite` modules |
| `crates/integration-tests/src/harness.rs` | create | `RepoFixture`, `RepoSpec` |
| `crates/integration-tests/src/suite.rs` | create | `run_standard_suite`, `collect_ts_files` |
| `crates/integration-tests/src/repos.rs` | create | `const` repo triples |
| `crates/integration-tests/tests/oss_repos.rs` | create | Per-repo `#[ignore]` test functions |
| `crates/integration-tests/tests/target_repo.rs` | update | Use shared helpers from lib |
| `.gitignore` | update | Ignore `tests/.repo-cache/` |

---

## Task breakdown

### INTEG-001 — Define `RepoFixture` and `RepoSpec` types

**Deliverable:** `src/harness.rs` with struct definitions, fields, and doc comments.
No method implementations yet — just the types and their doc comments.

**Test filter:** `harness_types`
**Context files:** this brief, `docs/tech-strategy.md`

**Smart criteria:**
- `RepoFixture` has exactly the 4 fields specified above with correct types
- `RepoSpec` has exactly the 5 fields specified above with correct types
- Both structs have inline doc comments explaining why each field exists

---

### INTEG-002 — Implement `RepoFixture::ensure()`

**Deliverable:** `RepoFixture::ensure()` implementation in `src/harness.rs`.

**Test filter:** `harness_ensure`
**Context files:** `src/harness.rs` (from INTEG-001)

**Smart criteria:**
- Creates `tests/.repo-cache/<name>/` if missing
- Clones with `--filter=blob:none` when cache absent
- Checks HEAD matches commit when cache present; fetches + checks out if mismatched
- Panics with a readable message (including the git command) on any failure
- Does not run any git command when cache is present and HEAD matches

---

### INTEG-003 — Implement `run_standard_suite`

**Deliverable:** `src/suite.rs` with `run_standard_suite` and `collect_ts_files`.

**Test filter:** `suite_`
**Context files:** `src/harness.rs`, `crates/graph/src/build.rs`, `crates/graph/src/affected.rs`

**Smart criteria:**
- Builds the graph exactly once per call
- Steps 3 and 4 emit a warning (not panic) when the sampler/changed file is absent from graph
- Performance timing wraps only `GraphBuilder::build`, not workspace discovery
- All 5 assertions use the fixture name as context prefix in the panic message

---

### INTEG-004 — Define initial repo constants

**Deliverable:** `src/repos.rs` with 6 `pub const` entries.

**Test filter:** *(unit test not required — constants only)*
**Context files:** this brief

**Smart criteria:**
- Each const is typed `(&'static str, &'static str, &'static str)` = `(name, url, commit)`
- All 6 repos from this brief are present
- Each constant has a doc comment summarising what it exercises

---

### INTEG-005 — Write per-repo test functions

**Deliverable:** `tests/oss_repos.rs` with 6 `#[test] #[ignore]` functions.

**Test filter:** `effect_ts`, `turborepo`, `radix_ui`, `trpc`, `shadcn_ui`, `react_router`
**Context files:** `src/repos.rs`, `src/harness.rs`, `src/suite.rs`

**Smart criteria:**
- Each function: calls `RepoFixture::ensure`, constructs a `RepoSpec`, calls `run_standard_suite`
- `min_packages` values match the estimates in this brief's repo table
- `max_build_secs` is set to 60 for all repos (conservative for first run)
- All functions are `#[ignore]` with a message explaining how to enable them

---

### INTEG-006 — Refactor `target_repo.rs` to use shared helpers

**Deliverable:** Updated `tests/target_repo.rs` that imports `collect_ts_files` and
`discover_workspace` from the lib rather than defining them inline.

**Test filter:** `target_repo_`
**Context files:** `tests/target_repo.rs`, `src/suite.rs`

**Smart criteria:**
- Inline `collect_ts_files_recursive`, `collect_ts_files`, `discover_workspace` definitions
  are removed
- File uses `use integration_tests::suite::{collect_ts_files, discover_workspace}` instead
- All existing test function names and assertions are preserved unchanged
- `cargo xtask verify` passes

---

## Verification

```bash
# 1. Full pipeline (no new regressions)
cargo xtask verify

# 2. Clone one OSS repo and run its suite
git clone --filter=blob:none https://github.com/Effect-TS/effect \
    tests/.repo-cache/effect-ts
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
# → 5 green assertions

# 3. Add a new repo without touching test logic
# → extend repos.rs + add one function to oss_repos.rs
```

---

## Out of scope

- Downloading pre-built repo archives
- CI scheduling for `--run-ignored` tests
- Store / CLI crates (in-memory graph only)
- Rust-language repos (TypeScript repos only)
- TSX parsing (current parser uses `LANGUAGE_TYPESCRIPT`; `.tsx` files are skipped)
