//! Tests for file-existence-set based extension probing.
//!
//! Verifies that `probe_extensions_with_set` produces the same results as the
//! VFS-based `probe_extensions` but uses a `HashSet<PathBuf>` for O(1) lookups
//! instead of filesystem stat calls.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use filescope_resolver::extension_probing::probe_extensions_with_set;

fn set_with(paths: &[&str]) -> HashSet<PathBuf> {
    paths.iter().map(|p| PathBuf::from(p)).collect()
}

#[test]
fn extensionless_resolves_ts_from_set() {
    let set = set_with(&["src/foo.ts", "src/foo.tsx"]);
    let result = probe_extensions_with_set(Path::new("src/foo"), &set);
    assert_eq!(result, Some(PathBuf::from("src/foo.ts")));
}

#[test]
fn extensionless_resolves_tsx_when_only_tsx_in_set() {
    let set = set_with(&["src/foo.tsx"]);
    let result = probe_extensions_with_set(Path::new("src/foo"), &set);
    assert_eq!(result, Some(PathBuf::from("src/foo.tsx")));
}

#[test]
fn js_remap_resolves_ts_from_set() {
    let set = set_with(&["src/utils.ts"]);
    let result = probe_extensions_with_set(Path::new("src/utils.js"), &set);
    assert_eq!(result, Some(PathBuf::from("src/utils.ts")));
}

#[test]
fn explicit_ts_extension_found_in_set() {
    let set = set_with(&["src/auth.ts"]);
    let result = probe_extensions_with_set(Path::new("src/auth.ts"), &set);
    assert_eq!(result, Some(PathBuf::from("src/auth.ts")));
}

#[test]
fn explicit_ts_extension_missing_from_set() {
    let set: HashSet<PathBuf> = HashSet::new();
    let result = probe_extensions_with_set(Path::new("src/missing.ts"), &set);
    assert_eq!(result, None);
}

#[test]
fn index_file_resolution_from_set() {
    let set = set_with(&["src/utils/index.ts"]);
    let result = probe_extensions_with_set(Path::new("src/utils"), &set);
    assert_eq!(result, Some(PathBuf::from("src/utils/index.ts")));
}

#[test]
fn js_index_fallback_from_set() {
    let set = set_with(&["src/utils/index.ts"]);
    let result = probe_extensions_with_set(Path::new("src/utils/index.js"), &set);
    assert_eq!(result, Some(PathBuf::from("src/utils/index.ts")));
}

#[test]
fn no_match_returns_none_from_set() {
    let set: HashSet<PathBuf> = HashSet::new();
    let result = probe_extensions_with_set(Path::new("src/missing"), &set);
    assert_eq!(result, None);
}

#[test]
fn mjs_remap_from_set() {
    let set = set_with(&["src/mod.mts"]);
    let result = probe_extensions_with_set(Path::new("src/mod.mjs"), &set);
    assert_eq!(result, Some(PathBuf::from("src/mod.mts")));
}

#[test]
fn mjs_no_index_fallback_from_set() {
    let set = set_with(&["src/mod/index.ts"]);
    let result = probe_extensions_with_set(Path::new("src/mod.mjs"), &set);
    assert_eq!(result, None);
}

#[test]
fn js_no_ts_match_returns_none_from_set() {
    let set: HashSet<PathBuf> = HashSet::new();
    let result = probe_extensions_with_set(Path::new("src/lib.js"), &set);
    assert_eq!(result, None);
}

/// Verifies that `..` segments in probe base paths are normalized before lookup.
/// Discovery paths are always normalized, so the set contains `/a/c/d.ts`.
/// A specifier like `../c/d` from `/a/b/foo.ts` produces base `/a/b/../c/d`.
/// The probe function must normalize before checking the set.
#[test]
fn parent_traversal_normalized_before_lookup() {
    let set = set_with(&["/a/c/d.ts"]);
    // Simulates base = dir.join("../c/d") where dir = "/a/b"
    let result = probe_extensions_with_set(Path::new("/a/b/../c/d"), &set);
    assert_eq!(result, Some(PathBuf::from("/a/c/d.ts")));
}
