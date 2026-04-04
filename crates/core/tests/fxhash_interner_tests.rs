use filescope_core::interner::{Interner, InternerExt};
use std::path::Path;

#[test]
fn intern_owned_returns_correct_id_and_resolves() {
    let mut interner = Interner::new();
    let id = interner.intern_owned("hello".to_string());
    assert_eq!(interner.resolve(id), "hello");
    assert_eq!(interner.len(), 1);
}

#[test]
fn intern_owned_deduplicates_with_intern() {
    let mut interner = Interner::new();
    let id1 = interner.intern("hello");
    let id2 = interner.intern_owned("hello".to_string());
    assert_eq!(id1, id2);
    assert_eq!(interner.len(), 1);
}

#[test]
fn intern_deduplicates_with_intern_owned() {
    let mut interner = Interner::new();
    let id1 = interner.intern_owned("hello".to_string());
    let id2 = interner.intern("hello");
    assert_eq!(id1, id2);
    assert_eq!(interner.len(), 1);
}

#[test]
fn intern_owned_different_strings_different_ids() {
    let mut interner = Interner::new();
    let id1 = interner.intern_owned("hello".to_string());
    let id2 = interner.intern_owned("world".to_string());
    assert_ne!(id1, id2);
    assert_eq!(interner.len(), 2);
    assert_eq!(interner.resolve(id1), "hello");
    assert_eq!(interner.resolve(id2), "world");
}

#[test]
fn intern_owned_lookup_returns_correct_id() {
    let mut interner = Interner::new();
    let id = interner.intern_owned("foo".to_string());
    assert_eq!(interner.lookup("foo"), Some(id));
}

#[test]
fn fxhash_interner_preserves_existing_behavior() {
    // Verify FxHashMap backing does not change observable behavior
    let mut interner = Interner::new();
    let ids: Vec<_> = (0..200)
        .map(|i| interner.intern(&format!("path/to/file_{}.ts", i)))
        .collect();
    assert_eq!(interner.len(), 200);
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(interner.resolve(*id), format!("path/to/file_{}.ts", i));
    }
}

#[test]
fn intern_owned_with_path_interop() {
    let mut interner = Interner::new();
    let id1 = interner.intern_owned("src/main.ts".to_string());
    let id2 = interner.intern_path(Path::new("src/main.ts"));
    assert_eq!(id1, id2);
    assert_eq!(interner.len(), 1);
}

#[test]
fn intern_owned_empty_string() {
    let mut interner = Interner::new();
    let id = interner.intern_owned(String::new());
    assert_eq!(interner.resolve(id), "");
    assert_eq!(interner.len(), 1);
}
