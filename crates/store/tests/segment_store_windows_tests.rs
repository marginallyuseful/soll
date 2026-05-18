//! Tests for Windows graceful no-cache deopt (SEG-014).
//!
//! On non-Unix platforms, `SegmentStore::open` returns `ErrorKind::Unsupported`
//! so `GitCache::open` propagates `None` and the pipeline runs without a blob cache.

#[cfg(unix)]
#[test]
fn segment_store_open_succeeds_on_unix() {
    use tempfile::TempDir;

    let tmp = TempDir::new().unwrap();
    let result = soll_store::segment::store::SegmentStore::open(tmp.path());

    // On Unix, open should succeed and return an Arc<SegmentStore>
    assert!(
        result.is_ok(),
        "SegmentStore::open should succeed on Unix platforms"
    );
    let store = result.unwrap();
    assert_eq!(
        store.segment_count(),
        0,
        "Newly opened store should have 0 segments"
    );
}

#[cfg(not(unix))]
#[test]
fn segment_store_open_returns_unsupported_on_windows() {
    use std::io::ErrorKind;
    use tempfile::TempDir;

    let tmp = TempDir::new().unwrap();
    let result = soll_store::segment::store::SegmentStore::open(tmp.path());

    assert!(
        result.is_err(),
        "SegmentStore::open should fail on non-Unix platforms"
    );
    let err = result.unwrap_err();
    assert_eq!(
        err.kind(),
        ErrorKind::Unsupported,
        "Expected Unsupported error, got: {:?}",
        err
    );
    assert!(
        err.to_string().contains("not supported on this platform"),
        "Error message should explain platform limitation: {}",
        err
    );
}
