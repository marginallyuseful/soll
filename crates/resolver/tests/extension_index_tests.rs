//! Tests for the pre-built extension resolution index.
//!
//! Verifies that `ExtensionIndex` maps extensionless stems (and JS-remapped
//! specifiers, and index-file directory paths) to resolved paths via a single
//! O(1) lookup, producing the same results as the multi-probe
//! `probe_extensions_with_set`.

use rustc_hash::FxHashSet;

use filescope_resolver::extension_probing::{
    build_extension_index, probe_extensions_with_index, probe_extensions_with_index_parts,
};

fn set_with(paths: &[&str]) -> FxHashSet<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

// --- ExtensionIndex construction ---

#[test]
fn index_contains_extensionless_stem() {
    let set = set_with(&["src/foo.ts"]);
    let idx = build_extension_index(&set);
    // "src/foo" should map to "src/foo.ts"
    assert_eq!(idx.get("src/foo"), Some(&"src/foo.ts".to_string()));
}

#[test]
fn index_ts_wins_over_tsx_for_same_stem() {
    let set = set_with(&["src/foo.ts", "src/foo.tsx"]);
    let idx = build_extension_index(&set);
    // .ts has higher priority than .tsx
    assert_eq!(idx.get("src/foo"), Some(&"src/foo.ts".to_string()));
}

#[test]
fn index_tsx_used_when_ts_absent() {
    let set = set_with(&["src/foo.tsx"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/foo"), Some(&"src/foo.tsx".to_string()));
}

#[test]
fn index_contains_js_remap_entry() {
    let set = set_with(&["src/utils.ts"]);
    let idx = build_extension_index(&set);
    // "src/utils.js" should remap to "src/utils.ts"
    assert_eq!(idx.get("src/utils.js"), Some(&"src/utils.ts".to_string()));
}

#[test]
fn index_contains_jsx_remap_entry() {
    let set = set_with(&["src/comp.tsx"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/comp.jsx"), Some(&"src/comp.tsx".to_string()));
}

#[test]
fn index_contains_mjs_remap_entry() {
    let set = set_with(&["src/mod.mts"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/mod.mjs"), Some(&"src/mod.mts".to_string()));
}

#[test]
fn index_contains_cjs_remap_entry() {
    let set = set_with(&["src/mod.cts"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/mod.cjs"), Some(&"src/mod.cts".to_string()));
}

#[test]
fn index_contains_directory_index_entry() {
    let set = set_with(&["src/utils/index.ts"]);
    let idx = build_extension_index(&set);
    // "src/utils" should map to "src/utils/index.ts" (directory index fallback)
    assert_eq!(
        idx.get("src/utils"),
        Some(&"src/utils/index.ts".to_string())
    );
}

#[test]
fn index_contains_js_index_remap_entry() {
    let set = set_with(&["src/utils/index.ts"]);
    let idx = build_extension_index(&set);
    // "src/utils/index.js" should remap to "src/utils/index.ts"
    assert_eq!(
        idx.get("src/utils/index.js"),
        Some(&"src/utils/index.ts".to_string())
    );
}

#[test]
fn index_direct_ts_entry() {
    // Files with explicit TS extensions are looked up directly (no stem entry needed).
    // But the index should contain the identity mapping for explicit .ts lookups.
    let set = set_with(&["src/auth.ts"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/auth.ts"), Some(&"src/auth.ts".to_string()));
}

#[test]
fn index_d_ts_lower_priority_than_ts() {
    let set = set_with(&["src/types.ts", "src/types.d.ts"]);
    let idx = build_extension_index(&set);
    // .ts wins over .d.ts for extensionless stem
    assert_eq!(idx.get("src/types"), Some(&"src/types.ts".to_string()));
}

#[test]
fn index_d_ts_used_when_ts_and_tsx_absent() {
    let set = set_with(&["src/types.d.ts"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/types"), Some(&"src/types.d.ts".to_string()));
}

#[test]
fn index_directory_index_tsx() {
    let set = set_with(&["src/components/index.tsx"]);
    let idx = build_extension_index(&set);
    assert_eq!(
        idx.get("src/components"),
        Some(&"src/components/index.tsx".to_string())
    );
}

#[test]
fn index_directory_index_ts_wins_over_tsx() {
    let set = set_with(&["src/utils/index.ts", "src/utils/index.tsx"]);
    let idx = build_extension_index(&set);
    assert_eq!(
        idx.get("src/utils"),
        Some(&"src/utils/index.ts".to_string())
    );
}

#[test]
fn index_extensionless_wins_over_directory_index() {
    // When both src/utils.ts and src/utils/index.ts exist,
    // extensionless probing finds src/utils.ts first (step 2 before step 3).
    let set = set_with(&["src/utils.ts", "src/utils/index.ts"]);
    let idx = build_extension_index(&set);
    assert_eq!(idx.get("src/utils"), Some(&"src/utils.ts".to_string()));
}

#[test]
fn index_empty_set_produces_empty_index() {
    let set: FxHashSet<String> = FxHashSet::default();
    let idx = build_extension_index(&set);
    assert_eq!(idx.len(), 0);
}

// --- probe_extensions_with_index ---

#[test]
fn probe_index_extensionless() {
    let set = set_with(&["src/foo.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/foo", &idx);
    assert_eq!(result, Some("src/foo.ts"));
}

#[test]
fn probe_index_js_remap() {
    let set = set_with(&["src/utils.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/utils.js", &idx);
    assert_eq!(result, Some("src/utils.ts"));
}

#[test]
fn probe_index_explicit_ts() {
    let set = set_with(&["src/auth.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/auth.ts", &idx);
    assert_eq!(result, Some("src/auth.ts"));
}

#[test]
fn probe_index_explicit_ts_missing() {
    let set: FxHashSet<String> = FxHashSet::default();
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/missing.ts", &idx);
    assert_eq!(result, None);
}

#[test]
fn probe_index_directory_index() {
    let set = set_with(&["src/utils/index.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/utils", &idx);
    assert_eq!(result, Some("src/utils/index.ts"));
}

#[test]
fn probe_index_no_match() {
    let set: FxHashSet<String> = FxHashSet::default();
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/missing", &idx);
    assert_eq!(result, None);
}

#[test]
fn probe_index_mjs_remap() {
    let set = set_with(&["src/mod.mts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/mod.mjs", &idx);
    assert_eq!(result, Some("src/mod.mts"));
}

#[test]
fn probe_index_mjs_no_index_fallback() {
    let set = set_with(&["src/mod/index.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/mod.mjs", &idx);
    assert_eq!(result, None);
}

#[test]
fn probe_index_js_no_ts_match() {
    let set: FxHashSet<String> = FxHashSet::default();
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index("src/lib.js", &idx);
    assert_eq!(result, None);
}

// --- probe_extensions_with_index_parts ---

#[test]
fn probe_index_parts_extensionless() {
    let set = set_with(&["src/foo.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index_parts("src", "foo", &idx);
    assert_eq!(result, Some("src/foo.ts"));
}

#[test]
fn probe_index_parts_js_remap() {
    let set = set_with(&["src/utils.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index_parts("src", "utils.js", &idx);
    assert_eq!(result, Some("src/utils.ts"));
}

#[test]
fn probe_index_parts_directory_index() {
    let set = set_with(&["src/utils/index.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index_parts("src", "utils", &idx);
    assert_eq!(result, Some("src/utils/index.ts"));
}

#[test]
fn probe_index_parts_empty_dir() {
    let set = set_with(&["foo.ts"]);
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index_parts("", "foo", &idx);
    assert_eq!(result, Some("foo.ts"));
}

#[test]
fn probe_index_parts_no_match() {
    let set: FxHashSet<String> = FxHashSet::default();
    let idx = build_extension_index(&set);
    let result = probe_extensions_with_index_parts("src", "missing", &idx);
    assert_eq!(result, None);
}
