use filescope_core::ids::{FileId, ModuleSpecifier, SymbolId};
use filescope_core::interner::{InternId, Interner};

#[test]
fn ids_file_id_new_and_resolve() {
    let mut interner = Interner::new();
    let intern_id = interner.intern("src/main.ts");
    let file_id = FileId::new(intern_id);
    assert_eq!(file_id.resolve(&interner), "src/main.ts");
}

#[test]
fn ids_symbol_id_new_and_resolve() {
    let mut interner = Interner::new();
    let intern_id = interner.intern("PLogger");
    let symbol_id = SymbolId::new(intern_id);
    assert_eq!(symbol_id.resolve(&interner), "PLogger");
}

#[test]
fn ids_module_specifier_new_and_resolve() {
    let mut interner = Interner::new();
    let intern_id = interner.intern("@scope/logger");
    let specifier = ModuleSpecifier::new(intern_id);
    assert_eq!(specifier.resolve(&interner), "@scope/logger");
}

#[test]
fn ids_file_id_equality() {
    let a = FileId::new(InternId(0));
    let b = FileId::new(InternId(0));
    let c = FileId::new(InternId(1));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn ids_symbol_id_equality() {
    let a = SymbolId::new(InternId(0));
    let b = SymbolId::new(InternId(0));
    let c = SymbolId::new(InternId(1));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn ids_module_specifier_equality() {
    let a = ModuleSpecifier::new(InternId(0));
    let b = ModuleSpecifier::new(InternId(0));
    let c = ModuleSpecifier::new(InternId(1));
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn ids_hash_in_collections() {
    use std::collections::HashSet;

    let mut files = HashSet::new();
    files.insert(FileId::new(InternId(0)));
    files.insert(FileId::new(InternId(0)));
    files.insert(FileId::new(InternId(1)));
    assert_eq!(files.len(), 2);

    let mut symbols = HashSet::new();
    symbols.insert(SymbolId::new(InternId(0)));
    symbols.insert(SymbolId::new(InternId(0)));
    assert_eq!(symbols.len(), 1);

    let mut specifiers = HashSet::new();
    specifiers.insert(ModuleSpecifier::new(InternId(0)));
    specifiers.insert(ModuleSpecifier::new(InternId(1)));
    assert_eq!(specifiers.len(), 2);
}

#[test]
fn ids_copy_semantics() {
    let a = FileId::new(InternId(42));
    let b = a; // Copy
    assert_eq!(a, b);

    let c = SymbolId::new(InternId(7));
    let d = c;
    assert_eq!(c, d);

    let e = ModuleSpecifier::new(InternId(3));
    let f = e;
    assert_eq!(e, f);
}

#[test]
fn ids_debug_format() {
    let file_id = FileId::new(InternId(0));
    let debug = format!("{:?}", file_id);
    assert!(debug.contains("FileId"));

    let symbol_id = SymbolId::new(InternId(0));
    let debug = format!("{:?}", symbol_id);
    assert!(debug.contains("SymbolId"));

    let specifier = ModuleSpecifier::new(InternId(0));
    let debug = format!("{:?}", specifier);
    assert!(debug.contains("ModuleSpecifier"));
}
