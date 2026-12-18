//! Cache round trip for Python files through the facts conversion layer.

use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, ModuleSpecifier, Span, SymbolId};
use soll_facts::cache_convert::{from_cached, to_cached};
use soll_facts::types::{ContentHash, FileFact};
use soll_parser::types::{ImportRecord, ImportedName, ParsedFile};
use soll_store::types::{CachedFileCategory, CachedLanguage};

const FINGERPRINT: [u8; 8] = [0; 8];

fn python_fact(interner: &mut Interner) -> FileFact {
    let path = "pkg/mod.py";
    let file_id = FileId::new(interner.intern(path));
    FileFact {
        file_id,
        path: RootRelativePath::new(path),
        category: FileCategory::Source(Language::Python),
        content_hash: ContentHash([1, 2, 3, 4, 5, 6, 7, 8]),
        parsed: ParsedFile {
            file_id,
            imports: vec![ImportRecord {
                specifier: ModuleSpecifier::new(interner.intern("a.b")),
                names: vec![ImportedName {
                    local: SymbolId::new(interner.intern("c")),
                    imported: SymbolId::new(interner.intern("c")),
                }],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                is_dynamic: false,
                span: Span { start: 0, end: 19 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    }
}

#[test]
fn python_category_converts_to_the_cached_python_language() {
    let mut interner = Interner::new();
    let fact = python_fact(&mut interner);
    let cached = to_cached(&fact, &interner, &FINGERPRINT);
    assert_eq!(
        cached.category,
        CachedFileCategory::Source(CachedLanguage::Python)
    );
}

#[test]
fn cached_python_language_converts_back_to_python() {
    let mut interner = Interner::new();
    let fact = python_fact(&mut interner);
    let cached = to_cached(&fact, &interner, &FINGERPRINT);
    let restored = from_cached(&cached, &mut Interner::new());
    assert_eq!(restored.category, FileCategory::Source(Language::Python));
    assert_eq!(restored.parsed.imports.len(), 1);
}
