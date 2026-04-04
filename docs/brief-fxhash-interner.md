# Brief: FxHash Interner with intern_owned

## Problem

The `Interner` in `crates/core/src/interner.rs` is the hottest code path in the cache merge phase. For 70K cached files with ~60 strings each, the merge calls `intern()` 4.2M times sequentially. At ~40ns per call, this takes ~169ms — the dominant cost in the facts phase.

Two inefficiencies:

1. **SipHash** — `HashMap<String, InternId>` uses SipHash by default. For short strings (symbol names, specifiers, paths), FxHash is 2-3x faster.
2. **Double `to_owned()`** — `intern(&str)` allocates the string twice on first insert: once for `strings.push(s.to_owned())` and once for `map.insert(s.to_owned(), id)`. When the caller already has an owned `String` (e.g. from `CachedFileFact` deserialization), both allocations are avoidable.

## Design

### Change 1: Switch to FxHashMap

Replace `HashMap<String, InternId>` with `FxHashMap<String, InternId>` in `crates/core/src/interner.rs`. Add `rustc-hash` dependency to `crates/core/Cargo.toml`.

### Change 2: Add `intern_owned(String)` method

```rust
pub fn intern_owned(&mut self, s: String) -> InternId {
    if let Some(&id) = self.map.get(s.as_str()) {
        return id;
    }
    let id = InternId(self.strings.len() as u32);
    self.map.insert(s.clone(), id);
    self.strings.push(s);
    id
}
```

One clone instead of two `to_owned()` calls. Callers that already have owned strings (from deserialization, `format!`, etc.) save one allocation entirely.

### Change 3: Use `intern_owned` in `from_cached`

In `crates/facts/src/cache_convert.rs`, `from_cached` resolves strings from `&CachedFileFact`. Since the cached struct owns its strings, `clone()` + `intern_owned()` saves one allocation vs `intern(&str)` which does `to_owned()` + `to_owned()`.

## Expected impact

FxHash alone: ~30-40% faster hash computation for short strings → merge drops from ~169ms to ~110ms.
Combined with `intern_owned`: merge drops to ~90-100ms.

## Scope

- `crates/core/Cargo.toml` — add `rustc-hash = "2"`
- `crates/core/src/interner.rs` — FxHashMap + `intern_owned`
- `crates/facts/src/cache_convert.rs` — use `intern_owned` where applicable

## Out of scope

- Concurrent interner (would require architectural change)
- String arena / bump allocation (future optimization)
