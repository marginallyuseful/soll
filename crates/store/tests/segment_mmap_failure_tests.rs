use soll_store::segment::writer::write_segment;

#[test]
fn test_segment_open_skips_mmap_failure_with_warning() {
    let tmp = tempfile::tempdir().unwrap();
    let packs = tmp.path().join("packs");
    std::fs::create_dir_all(&packs).unwrap();

    // Write a valid segment
    let entries = vec![([1u8; 8], vec![42u8; 10]), ([2u8; 8], vec![99u8; 20])];
    let seg_path = packs.join("00000000000000000000000000000001-0000000000000001.seg");
    write_segment(&seg_path, &entries).unwrap();

    // Verify the segment is valid by opening it normally first
    let seg = soll_store::segment::reader::Segment::open(&seg_path).unwrap();
    assert!(
        seg.is_some(),
        "segment should be valid before mmap failure injection"
    );

    // Now inject mmap failure for next open
    soll_store::segment::reader::inject_mmap_failure_for_next_open();

    // Attempt to open the segment with mmap failure injection active
    let result = soll_store::segment::reader::Segment::open(&seg_path).unwrap();

    // Should return Ok(None) treating it as cache miss
    assert!(
        result.is_none(),
        "segment open should return None on mmap failure"
    );
}
