use filescope_core::interner::{InternId, Interner, InternerExt};
use std::path::Path;

#[test]
fn interner_new_is_empty() {
    let interner = Interner::new();
    assert!(interner.is_empty());
    assert_eq!(interner.len(), 0);
}

#[test]
fn interner_intern_and_resolve() {
    let mut interner = Interner::new();
    let id = interner.intern("hello");
    assert_eq!(interner.resolve(id), "hello");
    assert_eq!(interner.len(), 1);
    assert!(!interner.is_empty());
}

#[test]
fn interner_deduplication() {
    let mut interner = Interner::new();
    let id1 = interner.intern("hello");
    let id2 = interner.intern("hello");
    assert_eq!(id1, id2);
    assert_eq!(interner.len(), 1);
}

#[test]
fn interner_different_strings_different_ids() {
    let mut interner = Interner::new();
    let id1 = interner.intern("hello");
    let id2 = interner.intern("world");
    assert_ne!(id1, id2);
    assert_eq!(interner.len(), 2);
    assert_eq!(interner.resolve(id1), "hello");
    assert_eq!(interner.resolve(id2), "world");
}

#[test]
fn interner_intern_path() {
    let mut interner = Interner::new();
    let id = interner.intern_path(Path::new("src/main.ts"));
    assert_eq!(interner.resolve(id), "src/main.ts");
}

#[test]
fn interner_intern_path_deduplication() {
    let mut interner = Interner::new();
    let id1 = interner.intern_path(Path::new("src/main.ts"));
    let id2 = interner.intern_path(Path::new("src/main.ts"));
    assert_eq!(id1, id2);
    assert_eq!(interner.len(), 1);
}

#[test]
fn interner_intern_id_copy_and_eq() {
    let id1 = InternId(0);
    let id2 = InternId(0);
    let id3 = InternId(1);
    assert_eq!(id1, id2);
    assert_ne!(id1, id3);
    // Copy trait
    let copied = id1;
    assert_eq!(copied, id1);
}

#[test]
fn interner_intern_id_hash() {
    use std::collections::HashSet;
    let mut set = HashSet::new();
    set.insert(InternId(0));
    set.insert(InternId(0));
    set.insert(InternId(1));
    assert_eq!(set.len(), 2);
}

#[test]
fn interner_get_returns_some_for_valid_id() {
    let mut interner = Interner::new();
    let id = interner.intern("hello");
    assert_eq!(interner.get(id), Some("hello"));
}

#[test]
fn interner_get_returns_none_for_out_of_bounds_id() {
    let interner = Interner::new();
    assert_eq!(interner.get(InternId(0)), None);
    assert_eq!(interner.get(InternId(999)), None);
}

#[test]
fn interner_many_strings() {
    let mut interner = Interner::new();
    let ids: Vec<_> = (0..100)
        .map(|i| interner.intern(&format!("str_{}", i)))
        .collect();
    assert_eq!(interner.len(), 100);
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(interner.resolve(*id), format!("str_{}", i));
    }
}
