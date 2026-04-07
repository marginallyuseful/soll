# Fix: PackageManagerReducer never loads lockfile + barrel detection gaps

## Context

`filescope diagnose` (and the normal build path) always recommends `package-manager = false` because the `PackageManagerReducer` receives a pre-built `LockfileDependencyIndex` at construction time, but **nobody ever loads it**. Both `FactsPipelineBuilder::build()` and `build_with_attribution()` call `compose_pipeline(&self.config, None)` — hardcoding `None`. The `load_dependency_index()` function exists in `crates/resolver/src/lockfile/mod.rs` but is never called from the pipeline.

Separately, `barrels = false` may surprise users whose barrel files mix a few local exports with re-exports. This is a separate investigation item.

## Approach

**Move lockfile loading into the reducer itself.** Follow the `TsconfigPathsReducer` pattern: construct empty, lazily load from `ctx.root`/`ctx.vfs` on first call using `RefCell`. This eliminates the `Option<LockfileDependencyIndex>` parameter from `compose_pipeline` entirely.

For cache invalidation: `context_fingerprint` hashes the lockfile content via `lockfile_content_hash(ctx.root, ctx.vfs)` instead of hashing the parsed index.

### Changes

#### 1. `PackageManagerReducer` — self-loading with lazy init

**File:** `crates/graph/src/reducer/builtins/package_manager.rs`

- Replace `index: LockfileDependencyIndex` field with `index: RefCell<Option<LockfileDependencyIndex>>`
- `new()` takes no arguments, initializes with `RefCell::new(None)`
- Add private `fn ensure_loaded(&self, ctx: &ReducerContext<'_>)` that calls `load_dependency_index(ctx.root, ctx.vfs)` on first call, stores result in the `RefCell`
- `resolve_specifier` calls `ensure_loaded`, then borrows the index
- `context_fingerprint` uses `lockfile_content_hash(ctx.root, ctx.vfs)` — hashes raw lockfile bytes, no need to load+parse

#### 2. `compose_pipeline` — remove dependency_index parameter

**File:** `crates/graph/src/compose.rs`

- Remove `dependency_index: Option<LockfileDependencyIndex>` parameter
- When `config.resolve.package_manager`: add `PackageManagerReducer::new()` unconditionally (no `if let Some(index)` guard)

#### 3. `FactsPipelineBuilder` — no changes needed

Both `build()` and `build_with_attribution()` already call `compose_pipeline(&self.config, ...)`. Once `compose_pipeline` drops the index param, the `None` disappears naturally.

#### 4. Test updates

**File:** `crates/graph/tests/package_manager_reducer_tests.rs`

- Tests use `MemoryFs` with a lockfile written into it (e.g. `pnpm-lock.yaml` at root) instead of constructing `LockfileDependencyIndex` directly
- `compose_pipeline_package_manager` tests drop the index parameter

**File:** `crates/cli/tests/diagnose_tests.rs`

- No changes needed (tests operate on `DiagnoseResult` directly, not the reducer)

#### 5. Barrel investigation (separate, lower priority)

Check if the strict "all exports must be re-exports" criterion misses common barrel patterns. If so, surface near-barrel counts in diagnose output. **Not blocking the lockfile fix.**

## Files to modify

- `crates/graph/src/reducer/builtins/package_manager.rs` — core change
- `crates/graph/src/compose.rs` — simplify signature
- `crates/graph/tests/package_manager_reducer_tests.rs` — update tests
- `crates/graph/src/facts_pipeline.rs` — update `compose_pipeline` calls (just remove `None` arg)

## Files to read (context)

- `crates/resolver/src/lockfile/mod.rs` — `load_dependency_index`, `lockfile_content_hash`
- `crates/resolver/src/tsconfig.rs` — `TsconfigStore` lazy-load pattern with `RefCell`
- `crates/graph/src/reducer/traits.rs` — `SpecifierReducer` trait, `context_fingerprint`

## Verification

```bash
cargo xtask verify                    # full pipeline (fmt + clippy + tests)
```

Key tests to watch:
- `package_manager_reducer::*` — all existing behavior preserved with new loading pattern
- `compose_pipeline_package_manager::*` — pipeline composition without index param
- `diagnose::*` — TOML generation unchanged
