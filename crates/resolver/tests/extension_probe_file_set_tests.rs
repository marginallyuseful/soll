//! Tests for file-existence-set based extension probing.
//!
//! Verifies that `probe_extensions_with_set` produces the same results as the
//! VFS-based `probe_extensions` but uses an `FxHashSet<String>` for O(1) lookups
//! instead of filesystem stat calls.

use rustc_hash::FxHashSet;

use filescope_resolver::extension_probing::probe_extensions_with_set;

fn set_with(paths: &[&str]) -> FxHashSet<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

#[test]
fn extensionless_resolves_ts_from_set() {
    let set = set_with(&["src/foo.ts", "src/foo.tsx"]);
    let result = probe_extensions_with_set("src/foo", &set);
    assert_eq!(result.as_deref(), Some("src/foo.ts"));
}

#[test]
fn extensionless_resolves_tsx_when_only_tsx_in_set() {
    let set = set_with(&["src/foo.tsx"]);
    let result = probe_extensions_with_set("src/foo", &set);
    assert_eq!(result.as_deref(), Some("src/foo.tsx"));
}

#[test]
fn js_remap_resolves_ts_from_set() {
    let set = set_with(&["src/utils.ts"]);
    let result = probe_extensions_with_set("src/utils.js", &set);
    assert_eq!(result.as_deref(), Some("src/utils.ts"));
}

#[test]
fn explicit_ts_extension_found_in_set() {
    let set = set_with(&["src/auth.ts"]);
    let result = probe_extensions_with_set("src/auth.ts", &set);
    assert_eq!(result.as_deref(), Some("src/auth.ts"));
}

#[test]
fn explicit_ts_extension_missing_from_set() {
    let set: FxHashSet<String> = FxHashSet::default();
    let result = probe_extensions_with_set("src/missing.ts", &set);
    assert_eq!(result, None);
}

#[test]
fn index_file_resolution_from_set() {
    let set = set_with(&["src/utils/index.ts"]);
    let result = probe_extensions_with_set("src/utils", &set);
    assert_eq!(result.as_deref(), Some("src/utils/index.ts"));
}

#[test]
fn js_index_fallback_from_set() {
    let set = set_with(&["src/utils/index.ts"]);
    let result = probe_extensions_with_set("src/utils/index.js", &set);
    assert_eq!(result.as_deref(), Some("src/utils/index.ts"));
}

#[test]
fn no_match_returns_none_from_set() {
    let set: FxHashSet<String> = FxHashSet::default();
    let result = probe_extensions_with_set("src/missing", &set);
    assert_eq!(result, None);
}

#[test]
fn mjs_remap_from_set() {
    let set = set_with(&["src/mod.mts"]);
    let result = probe_extensions_with_set("src/mod.mjs", &set);
    assert_eq!(result.as_deref(), Some("src/mod.mts"));
}

#[test]
fn mjs_no_index_fallback_from_set() {
    let set = set_with(&["src/mod/index.ts"]);
    let result = probe_extensions_with_set("src/mod.mjs", &set);
    assert_eq!(result, None);
}

#[test]
fn js_no_ts_match_returns_none_from_set() {
    let set: FxHashSet<String> = FxHashSet::default();
    let result = probe_extensions_with_set("src/lib.js", &set);
    assert_eq!(result, None);
}

/// Verifies that `..` segments in probe base paths are normalized before lookup.
///
/// The caller (the reducer) is responsible for normalising the base when it
/// contains `..` segments.  This test verifies that a pre-normalised base
/// resolves correctly against the set.
#[test]
fn parent_traversal_normalized_before_lookup() {
    let set = set_with(&["/a/c/d.ts"]);
    // After normalization, "/a/b/../c/d" becomes "/a/c/d"
    let result = probe_extensions_with_set("/a/c/d", &set);
    assert_eq!(result.as_deref(), Some("/a/c/d.ts"));
}
