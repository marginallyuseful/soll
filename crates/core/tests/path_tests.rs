//! Tests for RootRelativePath — verifies creation, conversion, ordering, and trait impls.

use soll_core::path::{RootRelativePath, WorkspacePath};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[test]
fn new_creates_from_string_slice() {
    let p = RootRelativePath::new("src/lib.rs");
    assert_eq!(p.as_str(), "src/lib.rs");
}

#[test]
fn new_creates_from_owned_string() {
    let s = String::from("src/main.rs");
    let p = RootRelativePath::new(s);
    assert_eq!(p.as_str(), "src/main.rs");
}

#[test]
fn as_str_returns_inner_string() {
    let p = RootRelativePath::new("foo/bar/baz.ts");
    assert_eq!(p.as_str(), "foo/bar/baz.ts");
}

#[test]
fn from_absolute_with_path_under_root_returns_some() {
    let root = Path::new("/workspace/project");
    let absolute = Path::new("/workspace/project/src/lib.rs");
    let result = RootRelativePath::from_absolute(absolute, root);
    assert!(result.is_some());
    assert_eq!(result.unwrap().as_str(), "src/lib.rs");
}

#[test]
fn from_absolute_with_path_not_under_root_returns_none() {
    let root = Path::new("/workspace/project");
    let absolute = Path::new("/other/place/file.rs");
    let result = RootRelativePath::from_absolute(absolute, root);
    assert!(result.is_none());
}

#[test]
fn from_absolute_with_identical_root_and_absolute_returns_empty() {
    let root = Path::new("/workspace/project");
    let absolute = Path::new("/workspace/project");
    let result = RootRelativePath::from_absolute(absolute, root);
    assert!(result.is_some());
    // When the path equals the root, the relative portion is empty
    assert_eq!(result.unwrap().as_str(), "");
}

#[test]
fn from_absolute_uses_forward_slashes() {
    // Ensures path separators are normalized to '/' regardless of OS
    let root = Path::new("/workspace/project");
    let absolute = Path::new("/workspace/project/src/components/button.tsx");
    let result = RootRelativePath::from_absolute(absolute, root).unwrap();
    assert!(
        !result.as_str().contains('\\'),
        "path must use forward slashes"
    );
    assert_eq!(result.as_str(), "src/components/button.tsx");
}

#[test]
fn to_path_joins_relative_onto_root() {
    let root = Path::new("/workspace/project");
    let p = RootRelativePath::new("src/lib.rs");
    let absolute = p.to_path(root);
    assert_eq!(absolute, Path::new("/workspace/project/src/lib.rs"));
}

#[test]
fn to_path_with_empty_relative_returns_root() {
    let root = Path::new("/workspace/project");
    let p = RootRelativePath::new("");
    let absolute = p.to_path(root);
    assert_eq!(absolute, Path::new("/workspace/project"));
}

#[test]
fn display_outputs_inner_string() {
    let p = RootRelativePath::new("src/lib.rs");
    assert_eq!(format!("{}", p), "src/lib.rs");
}

#[test]
fn as_ref_str_works() {
    let p = RootRelativePath::new("src/lib.rs");
    let s: &str = p.as_ref();
    assert_eq!(s, "src/lib.rs");
}

#[test]
fn partial_ord_and_ord_are_lexicographic() {
    let a = RootRelativePath::new("a/b.rs");
    let b = RootRelativePath::new("b/a.rs");
    let c = RootRelativePath::new("a/b.rs");
    assert!(a < b);
    assert!(b > a);
    assert_eq!(a, c);
}

#[test]
fn clone_produces_equal_value() {
    let original = RootRelativePath::new("src/lib.rs");
    let cloned = original.clone();
    assert_eq!(original, cloned);
}

#[test]
fn partial_eq_distinguishes_different_paths() {
    let a = RootRelativePath::new("src/lib.rs");
    let b = RootRelativePath::new("src/main.rs");
    assert_ne!(a, b);
}

#[test]
fn hash_allows_use_as_hashmap_key() {
    let mut map: HashMap<RootRelativePath, u32> = HashMap::new();
    let key = RootRelativePath::new("src/lib.rs");
    map.insert(key.clone(), 42);
    assert_eq!(map.get(&key), Some(&42));
    assert_eq!(map.get(&RootRelativePath::new("src/lib.rs")), Some(&42));
    assert_eq!(map.get(&RootRelativePath::new("src/other.rs")), None);
}

// ── WorkspacePath ────────────────────────────────────────────────────────────

#[test]
fn workspace_path_from_input_accepts_root_relative_form() {
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("src/lib.rs", root);
    assert_eq!(p.as_rel_str(), "src/lib.rs");
    assert_eq!(p.to_abs(), PathBuf::from("/ws/project/src/lib.rs"));
}

#[test]
fn workspace_path_from_input_strips_root_for_absolute_input() {
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("/ws/project/src/lib.rs", root);
    assert_eq!(p.as_rel_str(), "src/lib.rs");
    assert_eq!(p.to_abs(), PathBuf::from("/ws/project/src/lib.rs"));
}

#[test]
fn workspace_path_from_input_normalises_dots() {
    // `./` and `..` segments are resolved lexically before stripping.
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("/ws/project/src/./lib.rs", root);
    assert_eq!(p.as_rel_str(), "src/lib.rs");
}

#[test]
fn workspace_path_from_input_falls_back_to_input_when_absolute_outside_root() {
    // Absolute input not under the root is preserved verbatim — caller is
    // responsible for handling the unusual case.
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("/elsewhere/foo.rs", root);
    assert_eq!(p.as_rel_str(), "/elsewhere/foo.rs");
}

#[test]
fn workspace_path_root_returns_anchor() {
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("src/lib.rs", root);
    assert_eq!(p.root(), root);
}

#[test]
fn workspace_path_as_rel_returns_root_relative_path_value() {
    let root = Path::new("/ws/project");
    let p = WorkspacePath::from_input("src/lib.rs", root);
    assert_eq!(p.as_rel().as_str(), "src/lib.rs");
}

#[test]
fn workspace_path_strips_relative_root_prefix() {
    // When both the input and root are relative — the convention used by
    // MemoryFs-backed test fixtures — the root prefix is still stripped.
    let root = Path::new("project");
    let p = WorkspacePath::from_input("project/src/lib.rs", root);
    assert_eq!(p.as_rel_str(), "src/lib.rs");
}

#[test]
fn workspace_path_relative_input_without_root_prefix_is_preserved() {
    // Truly root-relative input (no `root` component prefix) is taken as-is.
    let root = Path::new("project");
    let p = WorkspacePath::from_input("src/lib.rs", root);
    assert_eq!(p.as_rel_str(), "src/lib.rs");
}

#[test]
fn workspace_path_into_rel_yields_owned_root_relative() {
    // `into_rel` consumes the WorkspacePath and yields an owned RootRelativePath
    // that outlives the borrow on root.
    let root = Path::new("/ws/project");
    let rel = WorkspacePath::from_input("/ws/project/src/lib.rs", root).into_rel();
    assert_eq!(rel.as_str(), "src/lib.rs");
}
