# Brief: Eliminate Double-Interning for Cache Hits (R1)

## Problem

For Tier 1/2 cache hits in `collect_facts`, every file goes through two interning passes:

1. **Parallel phase**: `from_cached(&cached, &mut local_interner)` interns all strings into a per-thread local interner.
2. **Merge phase**: `remap_fact(&mut fact, &local_interner, &mut shared_interner)` resolves each local `InternId` back to its string, then re-interns into the shared interner.

For 70K files with ~60 strings each, this is ~8.4M redundant HashMap operations. The facts phase takes ~200ms on warm cache; this optimization targets sub-50ms.

## Root cause

The parallel phase was designed for cache misses, where a local interner is necessary because the shared interner is `&mut` (not thread-safe). Cache hits are funneled through the same path unnecessarily: `from_cached` converts `CachedFileFact` (owned strings) into `FileFact` (interned IDs) using a local interner, only for the merge phase to reverse the interning and redo it into the shared interner.

## Design fix

For cache hits, skip the local interner entirely. Return the raw `CachedFileFact` from the parallel phase. In the merge phase, call `from_cached` directly into the shared interner.

1. **Change `ExtractResult`** to carry either a `FileFact` (cache miss, needs remap) or a `CachedFileFact` (cache hit, needs direct intern). Use an enum `ExtractPayload { Parsed(FileFact, Interner), Cached(CachedFileFact) }`.
2. **Dispatch in merge loop**: cache hit -> `from_cached(cached, &mut shared_interner)` directly; cache miss -> `remap_fact` as before.

All changes are in `crates/facts/src/collection.rs`. The `from_cached` and `to_cached` functions in `crates/facts/src/cache_convert.rs` are unchanged.

## Scope

- Modify `ExtractResult` type in `crates/facts/src/collection.rs`
- Modify parallel phase to return `CachedFileFact` directly for Tier 1/2 hits
- Modify merge phase to dispatch on the enum

## Out of scope

- Changes to `from_cached`/`to_cached` signatures
- Cache backend changes
- Other R2-R7 optimizations
