# Feature Brief 25 — Rust Test Selection via Import Graph

## Problem

`cargo xtask verify` runs the full `cargo nextest run` suite on every invocation,
regardless of which files changed. For a project with 331 `.rs` files across 15+ crates,
this means compiling and executing tests for crates that are completely unaffected by the
current change. On a typical TDD cycle where only one or two files are modified, this wastes
significant time running unrelated tests.

FileScope recently gained comprehensive Rust language support (parsing, resolution, workspace
discovery, graph construction). The same affected-set computation that powers TypeScript test
selection can now determine which Rust crates are affected by a change. This brief designs
the integration between FileScope's Rust import graph and `cargo xtask verify` to run only
the tests that matter.

### Concrete scenario

```
# Developer modifies crates/parser/src/rust.rs
# Currently: cargo xtask verify runs ALL tests (~150+ test functions across all crates)
# With test selection: only runs tests in parser, graph, integration-tests
#   (crates that transitively depend on parser)
```

---

## Scope

### In scope

- Add `--affected` flag to `cargo xtask verify` that enables test selection
- Shell out to `filescope affected` CLI to compute affected files
- Map affected files to Cargo package names
- Replace full `cargo nextest run` with package-scoped `cargo nextest run -p pkg1 -p pkg2 ...`
- Graceful fallback to full suite when filescope fails or produces no output

### Out of scope

- File-level or test-function-level granularity (crate-level is sufficient for Rust)
- Scoping `cargo fmt` or `cargo clippy` (these are fast and hard to scope correctly)
- `Cargo.lock` change detection (separate concern, not needed for source changes)
- Integration with CI (this is a local development speedup)

---

## Design

### Core concept: crate-level test selection

Rust's compilation model is crate-based. `cargo nextest` supports `-p <package>` to
restrict test execution to specific crates. The natural granularity for Rust test
selection is therefore **crate-level**: if any file in a crate is affected, run that
crate's tests.

The pipeline:

```
git working tree changes
        │
        ▼
filescope affected --base HEAD
        │ affected root-relative file paths
        ▼
map paths to crate directories
        │ unique crate dirs
        ▼
read Cargo.toml for package names
        │ package names
        ▼
cargo nextest run -p pkg1 -p pkg2 ...
```

### Component 1: `--affected` flag in verify

Add an `--affected` flag to `VerifyArgs`. When set:

1. After clippy passes (ensuring the workspace compiles), compute affected packages
2. If affected packages are found, replace the full nextest step with a scoped one
3. If zero affected packages, skip the nextest step entirely (nothing to test)
4. If filescope fails, fall back to the full nextest step

```rust
#[derive(Args)]
pub struct VerifyArgs {
    #[arg(long)]
    pub filter: Option<String>,

    #[arg(long)]
    pub mutants: bool,

    #[arg(long)]
    pub post_plan: bool,

    /// Run only tests in crates affected by uncommitted changes.
    /// Uses `filescope affected` to compute the affected set.
    /// Falls back to full suite if filescope is unavailable or fails.
    #[arg(long, conflicts_with = "filter")]
    pub affected: bool,
}
```

`--affected` conflicts with `--filter` because both constrain the nextest step.

### Component 2: affected package computation

A new function `compute_affected_packages()` that:

1. Runs `cargo run --release --bin filescope -- affected --base HEAD` as a subprocess
2. Parses the JSON output to extract the `data.files` array
3. Maps each root-relative path to a crate directory (first two path segments for `crates/X/`)
4. Reads each crate's `Cargo.toml` to get the `[package] name`
5. Returns a deduplicated `Vec<String>` of package names

```rust
/// Computes the set of Cargo package names affected by uncommitted changes.
///
/// Shells out to `filescope affected --base HEAD` and maps the returned
/// file paths to their owning crate's package name. Returns `Err` if
/// filescope is not available or produces invalid output.
fn compute_affected_packages() -> Result<Vec<String>, String>
```

**Path-to-crate mapping:** Given a root-relative path like `crates/parser/src/rust.rs`,
extract the crate directory `crates/parser/`, read `crates/parser/Cargo.toml`, and
extract `package.name`. Cache the Cargo.toml reads to avoid re-parsing.

**Edge cases:**
- Files outside `crates/` (e.g., `src/`, root-level files): skip, these don't map to testable crates
- Files in crates without tests: still include them in `-p` — nextest handles `--no-tests=pass`
- `xtask` crate itself: include if affected (it has tests)

### Component 3: nextest step construction

When `--affected` is set and `compute_affected_packages()` succeeds:

```rust
// No affected packages → skip nextest entirely
if packages.is_empty() {
    // No nextest step added
}

// Affected packages found → scoped nextest
else {
    steps.push(VerifyStep {
        label: format!("cargo nextest run -p {}", packages.join(" -p ")),
        args: ["cargo", "nextest", "run", "--no-tests=pass"]
            .into_iter()
            .chain(packages.iter().flat_map(|p| ["-p", p.as_str()]))
            .map(String::from)
            .collect(),
    });
}
```

### Component 4: graceful fallback

If `compute_affected_packages()` returns `Err`, log a warning and fall back to the
full nextest step. This ensures `--affected` never makes verify less reliable:

```
--- warning: filescope affected failed: <error>, falling back to full suite ---
--- cargo nextest run ---
```

### Integration with existing flags

| Flag combination | Behavior |
|---|---|
| `--affected` alone | Scoped nextest after fmt+clippy |
| `--affected --mutants` | Scoped nextest + mutants step |
| `--affected --post-plan` | Scoped nextest + integration tests |
| `--affected --filter` | Error: conflicting constraints |
| `--affected` + filescope fails | Warning + full nextest fallback |

---

## Tradeoffs

### 1. Crate-level vs file-level granularity

**Chosen:** Crate-level. Run all tests in affected crates rather than individual test files.

**Why:** Rust's compilation unit is the crate. `cargo nextest` doesn't support
file-level test selection — it compiles entire crates. Crate-level is the natural
and sufficient granularity. For a workspace with 15 crates, skipping even a few
unaffected crates saves meaningful compile and execution time.

### 2. Subprocess vs library dependency

**Chosen:** Shell out to the `filescope` binary rather than linking filescope crates
into xtask.

**Why:** Keeps xtask's dependency tree minimal. The filescope binary is already
compiled as part of the workspace. After `cargo clippy` passes (step 2 of verify),
the binary is guaranteed to be built. Subprocess overhead (~100ms) is negligible
compared to test execution time.

### 3. `--base HEAD` default

**Chosen:** Always use `--base HEAD` (uncommitted changes) rather than exposing
a `--base` flag.

**Why:** The primary use case is TDD development — you edit a file, run verify,
and want fast feedback. Uncommitted changes is the right default. For branch-level
changes, `--filter` or full verify already exist.

### 4. `--release` for filescope binary

**Chosen:** Run filescope with `--release` to get the optimized binary.

**Why:** The release binary is much faster for graph construction on large
workspaces. Since clippy already compiled the workspace, the incremental cost
of `--release` is minimal (just the final link step if not already cached).

---

## Gaps and limitations

### Gap 1: Only detects uncommitted changes

`--affected` uses `--base HEAD`, so it only picks up uncommitted modifications.
Changes that are already committed on the branch (but not on main) are not included.
This is acceptable for the TDD use case but means `--affected` should not replace
`--post-plan` for branch-level verification.

### Gap 2: New files not yet in git

Files that are untracked by git won't appear in the git diff. FileScope's discovery
uses `GitAll` mode for local development, which includes untracked files in the
graph, but the `--base HEAD` change detection only covers tracked files. Newly
created test files might not trigger their crate to run.

**Mitigation:** `cargo xtask verify` without `--affected` remains the safety net
for post-plan verification.

### Gap 3: Build script and proc macro changes

Changes to `build.rs` or proc macro crates affect compilation but may not show up
as import graph edges. FileScope excludes `build.rs` from the graph.

**Mitigation:** Conservative fallback — if filescope returns an empty affected set
but there are uncommitted changes, consider running the full suite. Implementation
deferred; the current scope accepts this gap.

---

## Verification strategy

```bash
# Unit tests: affected package computation with mock filescope output
cargo xtask verify --filter verify::tests

# Unit tests: step construction with affected packages
cargo xtask verify --filter verify_steps

# Manual: run against the filescope workspace itself
cargo xtask verify --affected
# Should output: "cargo nextest run -p <affected-packages>"
# and only run tests for affected crates

# Regression: filescope unavailable
PATH=/empty cargo xtask verify --affected
# Should warn and fall back to full suite
```

---

## Task breakdown (sketch)

Type-first decomposition:

1. **Types** — `AffectedArgs` extension, `AffectedPackages` result type
2. **Affected computation** — `compute_affected_packages()` function (subprocess + JSON parse + path mapping)
3. **Step integration** — Wire affected packages into `build_verify_steps()`
4. **Fallback** — Error handling in `run()` with warning + full-suite fallback
5. **Tests** — Unit tests for step construction, path mapping, JSON parsing
