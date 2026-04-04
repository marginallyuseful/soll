//! Tests for CachedResolution postcard round-trip serialization.
//!
//! Verifies that all four variants of CachedResolution survive a
//! postcard serialize → deserialize cycle with identical values.

use filescope_store::CachedResolution;

#[test]
fn cached_resolution_resolved_round_trip() {
    let original = CachedResolution::Resolved {
        path: "src/components/Button.tsx".to_string(),
    };
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: CachedResolution = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}

#[test]
fn cached_resolution_external_round_trip() {
    let original = CachedResolution::External {
        package_name: "@scope/pkg".to_string(),
    };
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: CachedResolution = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}

#[test]
fn cached_resolution_unresolved_round_trip() {
    let original = CachedResolution::Unresolved;
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: CachedResolution = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}

#[test]
fn cached_resolution_skip_round_trip() {
    let original = CachedResolution::Skip;
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: CachedResolution = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}
