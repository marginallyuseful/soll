# Plan: Feature Brief — OSS Integration Test Harness

## Context

`docs/test-strategy.md` §5 defines an OSS repository test suite (Layer 4 integration tests) covering 6 public repos, but the infrastructure to support it doesn't exist yet. The current integration test (`crates/integration-tests/tests/target_repo.rs`) hardcodes a single private repo at a fixed path and has no generalisation. The new brief must define:

1. A **repo harness** — a reusable helper that clones any repo at a pinned commit to `tests/.repo-cache/` and reuses the clone across runs.
2. A **standard test suite** — parameterised tests that run the same 5-step verification pattern against any configured repo.
3. An **initial repo set** — the 6 OSS repos from test-strategy.md §5, with pinned commits and per-repo expected values.

This is the infrastructure to validate that file-scopr's full pipeline (parse → resolve → graph) is correct against real-world codebases, not just the private target repo.

---

## What to write

Create `docs/briefs/04-oss-test-harness.md`.

### Brief sections

**Problem**

The integration test layer (Layer 4) has only one target (a private monorepo), uses a manually cloned path, and cannot be run in CI or by contributors. There is no mechanism to:
- Check out a repo at a pinned commit (reproducibility)
- Reuse clones across test runs (speed)
- Express per-repo expected values (expected package count, sampled cross-package imports, known affected-set sizes)
- Add new repos to the test suite without touching test logic

**Desired outcome**

```bash
# Run the full OSS test suite (all repos)
cargo nextest run -p integration-tests --run-ignored=all

# Run a single repo's suite
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
```

All repos pass all 5 standard assertions. New repos can be added by extending a `repos.toml` fixture.

---

**Repo harness design**

A `RepoFixture` helper in `crates/integration-tests/src/harness.rs`:

```rust
/// Clones `url` at `commit` to `tests/.repo-cache/<name>/` if not present,
/// or verifies the existing clone is at the right commit.
pub struct RepoFixture {
    pub name: &'static str,
    pub url: &'static str,
    pub commit: &'static str,
    pub root: PathBuf,
}

impl RepoFixture {
    pub fn ensure() -> Self { ... }  // git clone --depth 1 or skip if cached
}
```

The helper:
- Uses `git clone --depth 1 --branch <commit> <url> <path>` or `git fetch && git checkout <commit>` to pin the revision
- Panics with a clear message if git is unavailable
- All integration tests remain `#[ignore]` (run with `--run-ignored=all` only)
- Cache dir `tests/.repo-cache/` is already `.gitignore`d

---

**Standard test suite (5 steps, per repo)**

A macro or parameterised function `run_standard_suite(fixture: &RepoFixture, spec: &RepoSpec)`:

```rust
pub struct RepoSpec {
    /// Minimum expected workspace package count
    pub min_packages: usize,
    /// Sampled cross-package import: (importer_rel_path, expected_resolved_rel_path)
    pub sampled_resolution: Option<(&'static str, &'static str)>,
    /// File to use as changed input for affected-set pruning check
    pub changed_file_rel: &'static str,
    /// Affected set for that file must be < total file count (pruning sanity)
    pub max_affected_fraction: f64,  // e.g. 0.5 = at most 50% of files affected
    /// Full graph build must complete in <N seconds
    pub max_build_secs: u64,
}
```

Steps:
1. **Build graph → zero parse errors** — all TS files parsed without `ParseError` diagnostics
2. **Workspace discovery** — discovered package count ≥ `min_packages`
3. **Cross-package resolution sample** — if `sampled_resolution` is set, the specified importer's import resolves to the expected path (zero resolution errors for that file)
4. **Affected-set pruning** — `|affected(changed_file)| / |total_files| ≤ max_affected_fraction`
5. **Performance** — full graph build ≤ `max_build_secs`

---

**Initial repo set**

Define these in `crates/integration-tests/src/repos.rs` (as `const` statics) and in a fixture summary comment.

| Const name | Repo | URL | What it exercises |
|-----------|------|-----|-------------------|
| `EFFECT_TS` | Effect-TS/effect | `https://github.com/Effect-TS/effect` | 35+ pkgs, pnpm, `workspace:^`, rich exports, wildcard exports, barrel files |
| `TURBOREPO_EXAMPLES` | vercel/turborepo | `https://github.com/vercel/turborepo` (examples/kitchen-sink) | Multi-framework, dual ESM/CJS, `workspace:*`, tsconfig inheritance |
| `RADIX_UI` | radix-ui/primitives | `https://github.com/radix-ui/primitives` | 30+ pkgs, tsconfig paths, inter-component deps |
| `TRPC` | trpc/trpc | `https://github.com/trpc/trpc` | Type-only cross-package refs, complex exports |
| `SHADCN_UI` | shadcn-ui/ui | `https://github.com/shadcn-ui/ui` | Workspace aliases, exports patterns |
| `REACT_ROUTER` | remix-run/react-router | `https://github.com/remix-run/react-router` | tsconfig path edge cases |

For each repo, the brief must specify:
- A pinned commit SHA to use initially (contributor sets this at brief-writing time by checking latest main)
- Expected `min_packages`, `changed_file_rel`, `max_affected_fraction`, `max_build_secs`

---

**Refactoring the existing integration test**

`crates/integration-tests/tests/target_repo.rs` should be updated to use `RepoFixture` and `run_standard_suite` rather than duplicating the clone/assert logic. The private repo target remains as a separate fixture entry (with a note that it's only available in internal CI, and the test gracefully skips if the clone isn't present).

---

**Plan breakdown (tasks)**

Proposed decomposition (type-first):

| Task | Title | Deliverable |
|------|-------|-------------|
| INTEG-001 | Define `RepoFixture` and `RepoSpec` types | `crates/integration-tests/src/harness.rs` |
| INTEG-002 | Implement `RepoFixture::ensure()` (git clone/cache) | `crates/integration-tests/src/harness.rs` |
| INTEG-003 | Implement `run_standard_suite` | `crates/integration-tests/src/suite.rs` |
| INTEG-004 | Define initial repo constants | `crates/integration-tests/src/repos.rs` |
| INTEG-005 | Write tests for each OSS repo using the standard suite | `crates/integration-tests/tests/oss_repos.rs` |
| INTEG-006 | Refactor `target_repo.rs` to use harness | `crates/integration-tests/tests/target_repo.rs` |

---

**Out of scope**

- Downloading pre-built repo archives (git clone is sufficient)
- CI configuration for running ignored tests on schedule
- Store / CLI crates (in-memory graph only, same constraint as brief 03)
- Rust-language repos (TypeScript repos only, same constraint as brief 03)

---

**Verification**

```bash
# Clone one of the OSS repos manually to validate
git clone --depth 1 https://github.com/Effect-TS/effect tests/.repo-cache/effect-ts
cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'
# → all 5 assertions pass
```

---

## Critical files to modify / create

- `docs/briefs/04-oss-test-harness.md` — **create** (the brief itself)
- `crates/integration-tests/src/harness.rs` — **create** (RepoFixture, RepoSpec)
- `crates/integration-tests/src/suite.rs` — **create** (run_standard_suite)
- `crates/integration-tests/src/repos.rs` — **create** (const repo definitions)
- `crates/integration-tests/tests/oss_repos.rs` — **create** (per-repo test functions)
- `crates/integration-tests/tests/target_repo.rs` — **refactor** (use new harness)
- `crates/integration-tests/src/lib.rs` — **update** (expose new modules)

---

## Verification of this plan

After implementation:
1. `cargo xtask verify` passes (no new regressions)
2. Manually clone Effect-TS; run `cargo nextest run -p integration-tests --run-ignored=all -E 'test(effect_ts)'` → 5 green assertions
3. The brief document itself is clear enough to drive a planning session that produces SMART tasks with interface contracts and pre-written test specs
