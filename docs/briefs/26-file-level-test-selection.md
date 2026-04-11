# Feature Brief 26 — File-Level Nextest Filtering via Import Graph

## Problem

Brief 25 added `cargo xtask verify --affected` which scopes `cargo nextest` to
affected **crates** via `-p pkg1 -p pkg2`. This skips unaffected crates entirely,
but within an affected crate, ALL tests still run — even tests in modules that
have nothing to do with the changed file.

For a crate with many test modules (e.g., `filescope-graph` with 15+ test files),
a change to one module still compiles and executes every test in the crate.

### Concrete scenario

```
# Developer modifies crates/parser/src/rust.rs
# Brief 25: cargo nextest run -p filescope-parser
#   → runs ALL parser tests (~80 tests across 4 test files)
# This brief: cargo nextest run -E 'package(filescope-parser) & test(/^rust::/)'
#   → runs only tests in the rust module (~20 tests)
```

---

## Scope

### In scope

- Enrichment reducer that annotates graph nodes with nextest filter expressions
- Config provision `rust-test-filters` to enable the reducer
- `filescope.toml` at project root enabling the provision
- xtask `--affected` enhanced to produce file-level `-E` filter expressions
- Derive module paths from file paths for nextest filter construction

### Out of scope

- Test-function-level granularity (module-level is sufficient)
- CLI output format changes (xtask derives filters from file paths directly)
- Integration test binary filtering (crate-level is sufficient for `tests/` dir)

---

## Design

### Module path derivation

Given a root-relative file path, derive the Rust module path that nextest uses:

| File path | Module path | Nextest filter |
|---|---|---|
| `crates/parser/src/rust.rs` | `rust` | `test(/^rust::/)` |
| `crates/parser/src/lib.rs` | (root) | whole crate |
| `crates/core/src/annotations.rs` | `annotations` | `test(/^annotations::/)` |
| `crates/graph/src/reducer/builtins/rust.rs` | `reducer::builtins::rust` | `test(/^reducer::builtins::rust::/)` |
| `crates/parser/src/utils/mod.rs` | `utils` | `test(/^utils::/)` |

Algorithm:
1. Find the `src/` segment in the root-relative path
2. Take everything after `src/`, strip `.rs`
3. If `lib.rs` or `main.rs` → root module (no filter, use whole crate)
4. If `mod.rs` → use parent directory path
5. Replace `/` with `::`

### Component 1: Enrichment reducer `RustTestFilterEnricher`

Location: `crates/graph/src/reducer/builtins/rust_test_filter.rs`

For each `.rs` graph node with the `rust.has_test_module` annotation:
1. Derive module path from file path
2. Look up owning crate package name from workspace topology
3. Write `rust.nextest_filter` annotation with complete filter expression

This makes the filter available to graph consumers (NAPI, future adapters).

### Component 2: Config provision

Add `rust-test-filters: bool` to `[analysis]` section in `FilescopeConfig`.
Wire into `compose_pipeline` to conditionally add the enrichment reducer.

### Component 3: xtask file-level filtering

Modify the affected computation to produce nextest filter expressions:
1. For each affected `.rs` file, check if it likely contains tests (`#[test]` scan)
2. Derive module path and package name
3. Build per-file filter components: `package(pkg) & test(/^module::/)`
4. For root modules (lib.rs), include whole package: `package(pkg)`
5. Join all components with `|`
6. Pass to nextest as `-E '<expression>'`

### Interaction with `--filter`

The existing `--filter` flag passes through to nextest's test expression.
`--affected` now produces a file-level expression internally. These remain
mutually exclusive (enforced by clap `conflicts_with`).

---

## Tradeoffs

### 1. Derive filters in xtask vs expose from CLI

**Chosen:** Derive in xtask from file paths directly.

**Why:** Avoids modifying the CLI output format. Module path derivation is
trivial path manipulation. The enrichment reducer exists for graph consumers
(NAPI) but xtask doesn't need to round-trip through the CLI to get them.

### 2. Text scan for test presence vs rely on annotations

**Chosen:** Simple text scan for `#[test]` or `#[cfg(test)]` in xtask.

**Why:** Avoids needing the CLI to return annotations. A text scan is fast
(read a few KB, look for a string). False positives (matching in comments)
are harmless — they just include a file that produces no matching tests.

### 3. Module-level vs function-level granularity

**Chosen:** Module-level. Filter matches all tests in a module.

**Why:** Functions within a module typically test that module's code. Running
all tests in an affected module is the right granularity — it catches tests
that depend on the changed code without requiring symbol-level analysis.

---

## Verification strategy

```bash
# Unit tests for module path derivation
cargo xtask verify --filter affected::tests

# Unit tests for verify step construction with file-level filters
cargo xtask verify --filter verify::tests

# Manual: modify one file, check filter expression
echo "// change" >> crates/parser/src/rust.rs
cargo xtask verify --affected
# Should show: cargo nextest run -E 'package(filescope-parser) & test(/^rust::/)'
git checkout crates/parser/src/rust.rs
```
