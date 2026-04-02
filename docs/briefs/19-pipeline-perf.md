# Feature Brief 19 — Pipeline Performance

## Problem

The pipeline from fact extraction through specifier resolution dominates total wall-clock time. On a ~10k-file monorepo with one changed file, the current profile is:

| Phase | Time | % of total |
|-------|------|-----------|
| Discovery (listing) | 506ms | 5% |
| Topology | 814ms | 9% |
| Facts (parse + hash) | 5,990ms | 63% |
| ExtensionProbe | 1,101ms | 12% |
| Workspace resolver | 227ms | 2% |
| Enrichment | 42ms | <1% |
| Base graph + affected | 54ms | <1% |
| **Total** | **9,542ms** | |

Two phases account for 75% of wall-clock time: **fact extraction** (5,990ms) and **ExtensionProbe** (1,101ms).

---

## Desired Outcome

- **ExtensionProbe ≤100ms** — specifier resolution must not issue syscalls for known files.
- **Topology ≤200ms** — workspace discovery should parallelise package reads.
- **Facts phase: instrumented** — split timing into parallel-parse vs sequential-merge to guide future optimisation.
- **No behavioral changes.** Graph output, affected-set, and JSON contract remain identical. All existing tests pass.

---

## Accepted Scope

### 1. File existence set for ExtensionProbe

**Target:** ExtensionProbe from 1,101ms → <50ms

Build a `HashSet<PathBuf>` from the discovery file list before entering the reducer pipeline. Replace every `vfs.is_file()` call in `probe_extensions` with a hash lookup.

**Implementation approach:**

- Add a `file_set: &HashSet<PathBuf>` field to `ReducerContext`.
- Populate from `snapshot.all_files` in `build_graph`, normalising paths to match the form `probe_extensions` constructs (absolute, with `normalize_path` applied).
- Add `probe_extensions_with_set(base: &Path, file_set: &HashSet<PathBuf>) -> Option<PathBuf>` that does hash lookups instead of VFS calls. Keep the VFS variant for tests using `MemoryFs`.
- Alternatively, add a `HashSetVfs` wrapper that implements `Vfs` with O(1) `is_file` and delegates `read_to_string` to the inner VFS. This avoids changing `probe_extensions`' signature.

**Path normalisation concern:** Discovery returns absolute paths. `probe_extensions` receives `base` as `from_dir.join(stripped_specifier)`, which may contain `..` segments (e.g., `/project/src/components/../utils`). The `normalize_path` call in `ExtensionProbeReducer` happens *after* probing. The existence set must normalise its entries, and probe candidates must be normalised before lookup. Consider normalising `base` once before probing, then testing each candidate against the set.

### 2. Specifier resolution cache

**Target:** Further reduce ExtensionProbe redundancy after existence set

Cache `(directory, specifier) → SpecifierResolution` in the pipeline. The directory is the parent of the importing file. Many files in the same directory import the same specifiers.

**Implementation:**
- Add a `HashMap<(PathBuf, String), SpecifierResolution>` to `Pipeline` or `ReducerContext`.
- Before calling reducers, check the cache. On miss, resolve and insert.
- `SpecifierResolution` must implement `Clone` (or the cache stores the `FileId` directly).

**Expected savings:** In typical monorepos, 30-60% of specifier resolutions are duplicates. Combined with the existence set, this makes the specifier phase effectively free.

### 3. Topology parallelism

**Target:** Topology from 814ms → <200ms

After glob expansion identifies package directories, read `package.json` files in parallel with rayon:

```rust
let packages: Vec<_> = package_dirs.par_iter()
    .filter_map(|dir| read_package_json(dir, vfs))
    .collect();
```

rayon is already a workspace dependency. JSON parsing and file I/O per package are independent.

### 4. Facts phase instrumentation

**Target:** Understand where 5,990ms is spent to guide future optimisation.

Add split timing to `collect_facts` that separately measures:
- Wall-clock for the `par_iter` phase (parallel parse + I/O)
- Wall-clock for the sequential merge/remap phase

Expose these in `BuildTiming` and the CLI JSON output so future profiling runs show the split without external tooling.

---

## Suggested Implementation Order

| Priority | Change | Expected gain | Effort |
|----------|--------|--------------|--------|
| **P0** | File existence set for probing | −1,050ms | 1 task |
| **P0** | Specifier resolution cache | −200ms | 1 task |
| **P1** | Topology parallelism | −600ms | 1 task |
| **P1** | Facts phase instrumentation | 0ms (enabler) | 1 task |

**Expected total savings:** −1,850ms → ~7,700ms total

---

## Constraints

- **No behavioral changes.** Byte-identical graph output for the same input.
- **No new external dependencies** beyond rayon (already in the workspace).
- **VFS trait stays.** The existence set is an optimisation layer on top of VFS, not a replacement. Tests using `MemoryFs` must continue to work.
- **Interner contract stays.** `FileId` values may differ across runs (interning order is non-deterministic with parallelism), but that's already the case.

---

## Open Questions

1. **Path normalisation for existence set.** What form do discovery paths and probe candidates use? Both must be normalised identically for hash lookups to work. The `normalize_path` call in `ExtensionProbeReducer` suggests `..` segments appear in probe paths. Need to audit whether discovery paths go through the same normalisation.

2. **Workspace resolver (227ms).** Not analysed in detail. If it also issues VFS calls for package entry point resolution, it would benefit from the same existence set approach. Worth profiling after the ExtensionProbe optimisation lands.
