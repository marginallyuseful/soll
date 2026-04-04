//! Tests for the `FileId::from_root_relative` canonical constructor.
//!
//! These tests verify that `FileId` values interned via `from_root_relative`
//! are consistent with the underlying `RootRelativePath` string, ensuring
//! the interner key and the display path always agree.

use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::path::RootRelativePath;

#[test]
fn from_root_relative_interns_path_string() {
    let mut interner = Interner::new();
    let path = RootRelativePath::new("src/index.ts");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    assert_eq!(file_id.resolve(&interner), "src/index.ts");
}

#[test]
fn from_root_relative_deduplicates() {
    let mut interner = Interner::new();
    let path1 = RootRelativePath::new("src/utils.ts");
    let path2 = RootRelativePath::new("src/utils.ts");
    let id1 = FileId::from_root_relative(&path1, &mut interner);
    let id2 = FileId::from_root_relative(&path2, &mut interner);
    assert_eq!(id1, id2);
}

#[test]
fn from_root_relative_matches_manual_intern() {
    let mut interner = Interner::new();
    let path = RootRelativePath::new("src/lib.rs");
    let id_via_constructor = FileId::from_root_relative(&path, &mut interner);
    let id_via_manual = FileId::new(interner.intern("src/lib.rs"));
    assert_eq!(id_via_constructor, id_via_manual);
}

#[test]
fn from_root_relative_different_paths_differ() {
    let mut interner = Interner::new();
    let a = FileId::from_root_relative(&RootRelativePath::new("src/a.ts"), &mut interner);
    let b = FileId::from_root_relative(&RootRelativePath::new("src/b.ts"), &mut interner);
    assert_ne!(a, b);
}

#[test]
fn from_root_relative_resolves_back_to_root_relative_string() {
    let mut interner = Interner::new();
    let path = RootRelativePath::new("packages/core/src/index.ts");
    let file_id = FileId::from_root_relative(&path, &mut interner);
    // The resolved string must be root-relative (no leading /)
    let resolved = file_id.resolve(&interner);
    assert!(
        !resolved.starts_with('/'),
        "FileId should resolve to root-relative path, got: {resolved}"
    );
    assert_eq!(resolved, path.as_str());
}
