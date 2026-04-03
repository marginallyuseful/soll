//! Tests for SpecifierResolution and ReducerContext types.

use filescope_graph::reducer::types::SpecifierResolution;

#[test]
fn reducer_types_specifier_resolution_skip_is_distinct() {
    assert_ne!(SpecifierResolution::Skip, SpecifierResolution::Unresolved);
}

#[test]
fn reducer_types_specifier_resolution_resolved_stores_file_id() {
    use filescope_core::{FileId, Interner};
    let mut interner = Interner::new();
    let fid = FileId::new(interner.intern("src/a.ts"));
    let res = SpecifierResolution::Resolved { file_id: fid };
    if let SpecifierResolution::Resolved { file_id } = res {
        assert_eq!(file_id, fid);
    } else {
        panic!("expected Resolved");
    }
}

#[test]
fn reducer_types_specifier_resolution_external_stores_package_name() {
    let res = SpecifierResolution::External {
        package_name: "react".to_string(),
    };
    if let SpecifierResolution::External { package_name } = res {
        assert_eq!(package_name, "react");
    } else {
        panic!("expected External");
    }
}

#[test]
fn reducer_types_specifier_resolution_is_debug() {
    let res = SpecifierResolution::Unresolved;
    assert!(!format!("{res:?}").is_empty());
}
