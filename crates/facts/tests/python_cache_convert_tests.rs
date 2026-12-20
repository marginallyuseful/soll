//! Cache round trip for Python files through the facts conversion layer.

use soll_core::annotations::Annotations;
use soll_core::category::{FileCategory, Language};
use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, ModuleSpecifier, Span, SymbolId};
use soll_facts::cache_convert::{from_cached, to_cached};
use soll_facts::types::{ContentHash, FileFact};
use soll_parser::python::{
    PythonBound, PythonPathAnchor, PythonPathKind, PythonPathRef, PythonSite, PythonSiteClass,
    PythonSiteKind, PythonStringTarget, PYTHON_PATH_REFS, PYTHON_SITES, PYTHON_STRING_TARGETS,
};
use soll_parser::types::{ImportRecord, ImportedName, ParsedFile};
use soll_store::types::{CachedFileCategory, CachedLanguage};

const FINGERPRINT: [u8; 8] = [0; 8];

fn python_fact(interner: &mut Interner, annotations: Annotations) -> FileFact {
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
                all_specifiers_type: false,
                is_side_effect: false,
                is_dynamic: false,
                span: Span { start: 0, end: 19 },
            }],
            exports: vec![],
            annotations: Annotations::new(),
        },
        annotations,
    }
}

fn python_annotations() -> Annotations {
    let mut annotations = Annotations::new();
    annotations.set(
        &PYTHON_STRING_TARGETS,
        &vec![PythonStringTarget {
            target: "a.b.f".to_string(),
            start: 3,
            end: 10,
        }],
    );
    annotations.set(
        &PYTHON_PATH_REFS,
        &vec![PythonPathRef {
            kind: PythonPathKind::FileRead,
            anchor: PythonPathAnchor::FileDir,
            path: "data/a.json".to_string(),
            start: 1,
            end: 2,
        }],
    );
    annotations.set(
        &PYTHON_SITES,
        &vec![PythonSite {
            kind: PythonSiteKind::ComputedImport,
            class: Some(PythonSiteClass::Bounded(PythonBound::Table(vec![
                "x.a".to_string(),
                "x.b".to_string(),
            ]))),
            start: 5,
            end: 9,
            line: 2,
            column: 3,
        }],
    );
    annotations
}

#[test]
fn python_category_converts_to_the_cached_python_language() {
    let mut interner = Interner::new();
    let fact = python_fact(&mut interner, Annotations::new());
    let cached = to_cached(&fact, &interner, &FINGERPRINT);
    assert_eq!(
        cached.category,
        CachedFileCategory::Source(CachedLanguage::Python)
    );
}

#[test]
fn cached_python_language_converts_back_to_python() {
    let mut interner = Interner::new();
    let fact = python_fact(&mut interner, Annotations::new());
    let cached = to_cached(&fact, &interner, &FINGERPRINT);
    let restored = from_cached(&cached, &mut Interner::new());
    assert_eq!(restored.category, FileCategory::Source(Language::Python));
    assert_eq!(restored.parsed.imports.len(), 1);
}

#[test]
fn python_annotations_survive_the_cache_round_trip() {
    let mut interner = Interner::new();
    let fact = python_fact(&mut interner, python_annotations());
    let cached = to_cached(&fact, &interner, &FINGERPRINT);
    let restored = from_cached(&cached, &mut Interner::new());
    let expected = python_annotations();
    assert_eq!(
        restored.annotations.get(&PYTHON_STRING_TARGETS),
        expected.get(&PYTHON_STRING_TARGETS)
    );
    assert_eq!(
        restored.annotations.get(&PYTHON_PATH_REFS),
        expected.get(&PYTHON_PATH_REFS)
    );
    assert_eq!(
        restored.annotations.get(&PYTHON_SITES),
        expected.get(&PYTHON_SITES)
    );
    assert!(restored.annotations.get(&PYTHON_SITES).is_some());
}
