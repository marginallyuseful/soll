//! Tests for the `raw_specifier` field on `FileEdge`.
//!
//! Pins the type-foundation half of the raw-specifier feature: that the field
//! exists on the public `FileEdge` struct, accepts both `Some(ModuleSpecifier)`
//! and `None`, and survives a serde JSON round-trip.

use soll_core::{FileId, Interner, ModuleSpecifier};
use soll_graph::{EdgeKind, FileEdge};

/// `FileEdge` constructs with `raw_specifier: Some(ModuleSpecifier)`.
///
/// Verifies the new field is part of the struct's public surface and stores
/// an interned specifier id.
#[test]
fn edge_raw_specifier_types_some_value_round_trips() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/index.ts"));
    let to = FileId::new(interner.intern("src/utils.ts"));
    let spec = ModuleSpecifier::new(interner.intern("./utils"));

    let edge = FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: Some(spec),
    };

    let stored = edge.raw_specifier.expect("raw_specifier should be Some");
    assert_eq!(
        stored, spec,
        "stored ModuleSpecifier should equal the input"
    );
    assert_eq!(
        stored.resolve(&interner),
        "./utils",
        "ModuleSpecifier should resolve back to the original specifier text"
    );
}

/// `FileEdge` constructs with `raw_specifier: None` for synthetic edges.
///
/// Synthetic edges (config relationships, plugin-authored edges) carry no
/// source-text specifier, so `None` must be a valid value.
#[test]
fn edge_raw_specifier_types_none_value_for_synthetic_edges() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/test.ts"));
    let to = FileId::new(interner.intern("vitest.config.ts"));

    let edge = FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    };

    assert!(
        edge.raw_specifier.is_none(),
        "synthetic edges should carry raw_specifier == None"
    );
}

/// `FileEdge` round-trips through serde (postcard), preserving `raw_specifier`.
///
/// `ModuleSpecifier` wraps an `InternId(u32)`, so the serialized form is just
/// the integer id. The test pins that the field is present on the wire and
/// deserializes back to the same value.
#[test]
fn edge_raw_specifier_types_serde_round_trip_some() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/a.ts"));
    let to = FileId::new(interner.intern("src/b.ts"));
    let spec = ModuleSpecifier::new(interner.intern("./b"));

    let edge = FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: Some(spec),
    };

    let encoded: Vec<u8> = postcard::to_allocvec(&edge).expect("FileEdge should serialize");
    let decoded: FileEdge = postcard::from_bytes(&encoded).expect("FileEdge should deserialize");

    assert_eq!(
        decoded.raw_specifier, edge.raw_specifier,
        "raw_specifier should round-trip through serde unchanged"
    );
}

/// `FileEdge` with `raw_specifier: None` round-trips through serde unchanged.
#[test]
fn edge_raw_specifier_types_serde_round_trip_none() {
    let mut interner = Interner::new();
    let from = FileId::new(interner.intern("src/a.ts"));
    let to = FileId::new(interner.intern("src/b.ts"));

    let edge = FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    };

    let encoded: Vec<u8> = postcard::to_allocvec(&edge).expect("FileEdge should serialize");
    let decoded: FileEdge = postcard::from_bytes(&encoded).expect("FileEdge should deserialize");

    assert!(
        decoded.raw_specifier.is_none(),
        "raw_specifier: None should round-trip as None"
    );
}
