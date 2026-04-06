//! Tests for `EdgeKind` enum and the `kind` field on `FileEdge`.
//!
//! These tests define correctness for FGRAPH-001. They run under the
//! `edge_kind` filter: `cargo xtask verify --filter edge_kind`.

use filescope_core::annotations::Annotations;
use filescope_core::symbol_flow::{SymbolFlow, SYMBOL_FLOW_KEY};
use filescope_core::{FileId, Interner, SymbolId};
use filescope_graph::types::{EdgeKind, FileEdge};

// ── EdgeKind trait bounds ──────────────────────────────────────────────────

/// `EdgeKind` must be `Debug` so it can appear in assertion output.
#[test]
fn edge_kind_is_debug() {
    let k = EdgeKind::Resolved;
    assert!(!format!("{:?}", k).is_empty());
}

/// `EdgeKind` must be `Clone` and `Copy` — edges are frequently copied.
#[test]
fn edge_kind_is_clone_and_copy() {
    let k = EdgeKind::Unresolved;
    let k2 = k; // Copy
    let k3 = k.clone(); // Clone
    assert_eq!(k2, k3);
}

/// `EdgeKind` must be `PartialEq` and `Eq` for use in assertions and collections.
#[test]
fn edge_kind_is_eq() {
    assert_eq!(EdgeKind::Resolved, EdgeKind::Resolved);
    assert_ne!(EdgeKind::Resolved, EdgeKind::Unresolved);
    assert_ne!(EdgeKind::TypeOnly, EdgeKind::Dynamic);
    assert_ne!(EdgeKind::Dynamic, EdgeKind::SideEffect);
}

/// `EdgeKind` must be `Hash` so it can be used as a `HashMap` key or in `HashSet`.
#[test]
fn edge_kind_is_hash() {
    use std::collections::HashSet;
    let mut set = HashSet::new();
    set.insert(EdgeKind::Resolved);
    set.insert(EdgeKind::Unresolved);
    set.insert(EdgeKind::TypeOnly);
    set.insert(EdgeKind::Dynamic);
    set.insert(EdgeKind::SideEffect);
    assert_eq!(set.len(), 5);
}

// ── EdgeKind::default() ───────────────────────────────────────────────────

/// `EdgeKind::default()` must return `EdgeKind::Resolved` so that existing
/// `FileEdge` constructions that don't set a kind remain backward-compatible.
#[test]
fn edge_kind_default_is_resolved() {
    assert_eq!(EdgeKind::default(), EdgeKind::Resolved);
}

// ── All five variants exist ───────────────────────────────────────────────

/// Exhaustively exercises all five variants to ensure none are missing.
#[test]
fn edge_kind_all_variants_are_distinct() {
    let variants = [
        EdgeKind::Resolved,
        EdgeKind::Unresolved,
        EdgeKind::TypeOnly,
        EdgeKind::Dynamic,
        EdgeKind::SideEffect,
    ];
    for i in 0..variants.len() {
        for j in 0..variants.len() {
            if i == j {
                assert_eq!(variants[i], variants[j]);
            } else {
                assert_ne!(variants[i], variants[j]);
            }
        }
    }
}

// ── FileEdge.kind field ───────────────────────────────────────────────────

/// `FileEdge` constructed with `kind: EdgeKind::Resolved` stores the value.
#[test]
fn file_edge_kind_field_stores_resolved() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/a.ts"));
    let to = FileId::new(interner.intern("src/b.ts"));

    let edge = FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::Resolved,
    };
    assert_eq!(edge.kind, EdgeKind::Resolved);
}

/// `FileEdge` constructed with `kind: EdgeKind::TypeOnly` stores the value.
#[test]
fn file_edge_kind_field_stores_type_only() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/a.ts"));
    let to = FileId::new(interner.intern("src/types.ts"));
    let sym = SymbolId::new(interner.intern("Foo"));

    let edge = FileEdge {
        from,
        to,
        annotations: {
            let mut a = Annotations::new();
            a.set(SYMBOL_FLOW_KEY, &SymbolFlow::named(vec![sym]));
            a
        },
        is_type_only: true,
        kind: EdgeKind::TypeOnly,
    };
    assert_eq!(edge.kind, EdgeKind::TypeOnly);
}

/// `FileEdge` constructed with `kind: EdgeKind::Dynamic` stores the value.
#[test]
fn file_edge_kind_field_stores_dynamic() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/loader.ts"));
    let to = FileId::new(interner.intern("src/module.ts"));

    let edge = FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::Dynamic,
    };
    assert_eq!(edge.kind, EdgeKind::Dynamic);
}

/// `FileEdge` constructed with `kind: EdgeKind::SideEffect` stores the value.
#[test]
fn file_edge_kind_field_stores_side_effect() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/app.ts"));
    let to = FileId::new(interner.intern("src/styles.css"));

    let edge = FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::SideEffect,
    };
    assert_eq!(edge.kind, EdgeKind::SideEffect);
}

/// `FileEdge` constructed with `kind: EdgeKind::Unresolved` stores the value.
#[test]
fn file_edge_kind_field_stores_unresolved() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/main.ts"));
    let to = FileId::new(interner.intern("src/missing.ts"));

    let edge = FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::Unresolved,
    };
    assert_eq!(edge.kind, EdgeKind::Unresolved);
}

/// `EdgeKind::default()` is usable as a struct field default.
#[test]
fn file_edge_kind_default_value_is_resolved() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/x.ts"));
    let to = FileId::new(interner.intern("src/y.ts"));

    let edge = FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::default(),
    };
    assert_eq!(edge.kind, EdgeKind::Resolved);
}
