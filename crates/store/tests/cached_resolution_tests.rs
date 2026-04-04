//! Tests for CachedResolution and ResolutionCacheKey postcard round-trip serialization.
//!
//! Verifies that all four variants of CachedResolution and the ResolutionCacheKey
//! struct survive a postcard serialize → deserialize cycle with identical values.

use filescope_store::{CachedResolution, ResolutionCacheKey};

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

#[test]
fn cached_resolution_key_round_trip() {
    let original = ResolutionCacheKey {
        reducer_name: "ExtensionProbe".to_string(),
        specifier: "./utils".to_string(),
        from_dir: "src/components".to_string(),
        context_fingerprint: Some([0xAA; 8]),
    };
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: ResolutionCacheKey = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}

#[test]
fn cached_resolution_key_without_fingerprint_round_trip() {
    let original = ResolutionCacheKey {
        reducer_name: "Workspace".to_string(),
        specifier: "react".to_string(),
        from_dir: "src".to_string(),
        context_fingerprint: None,
    };
    let bytes = postcard::to_allocvec(&original).expect("serialize");
    let decoded: ResolutionCacheKey = postcard::from_bytes(&bytes).expect("deserialize");
    assert_eq!(original, decoded);
}
