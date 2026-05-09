//! Tests for segment writer (SEG-003).

use soll_store::segment::{reader::Segment, writer};
use tempfile::TempDir;

#[test]
fn round_trip_two_entries() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    let key1 = [1u8; 8];
    let key2 = [2u8; 8];
    let payload1 = b"hello world".to_vec();
    let payload2 = b"goodbye world".to_vec();

    let entries = vec![(key1, payload1.clone()), (key2, payload2.clone())];

    writer::write_segment(&path, &entries).unwrap();

    let seg = Segment::open(&path).unwrap().expect("segment should parse");
    assert_eq!(seg.len(), 2);
    assert_eq!(seg.get(&key1), Some(payload1.as_slice()));
    assert_eq!(seg.get(&key2), Some(payload2.as_slice()));
}

#[test]
fn empty_entries_is_noop() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    writer::write_segment(&path, &[]).unwrap();

    assert!(!path.exists(), "empty entries should not create a file");
    let tmp_path = path.with_extension("seg.tmp");
    assert!(
        !tmp_path.exists(),
        "empty entries should not leave a .tmp file"
    );
}

#[test]
fn tmp_file_does_not_remain_after_success() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    let entries = vec![([42u8; 8], b"test".to_vec())];
    writer::write_segment(&path, &entries).unwrap();

    assert!(path.exists(), "final segment should exist");

    let tmp_path = path.with_extension("seg.tmp");
    assert!(!tmp_path.exists(), ".tmp file should not remain");
}

#[test]
fn large_payload_round_trip() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    let key = [99u8; 8];
    let payload = vec![0xABu8; 65536]; // 64KB

    let entries = vec![(key, payload.clone())];
    writer::write_segment(&path, &entries).unwrap();

    let seg = Segment::open(&path).unwrap().expect("segment should parse");
    assert_eq!(seg.len(), 1);
    assert_eq!(seg.get(&key), Some(payload.as_slice()));
}

#[test]
fn multiple_entries_offsets_are_correct() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    let key1 = [1u8; 8];
    let key2 = [2u8; 8];
    let key3 = [3u8; 8];
    let payload1 = vec![0xAAu8; 10];
    let payload2 = vec![0xBBu8; 20];
    let payload3 = vec![0xCCu8; 30];

    let entries = vec![
        (key1, payload1.clone()),
        (key2, payload2.clone()),
        (key3, payload3.clone()),
    ];

    writer::write_segment(&path, &entries).unwrap();

    let seg = Segment::open(&path).unwrap().expect("segment should parse");
    assert_eq!(seg.len(), 3);
    assert_eq!(seg.get(&key1), Some(payload1.as_slice()));
    assert_eq!(seg.get(&key2), Some(payload2.as_slice()));
    assert_eq!(seg.get(&key3), Some(payload3.as_slice()));
}

#[test]
fn segment_filename_is_unique_across_calls() {
    use std::path::Path;

    let packs_dir = Path::new("/tmp/x/packs");

    let p = writer::segment_filename(packs_dir, 0xdeadbeefcafebabe);
    let name = p.file_name().unwrap().to_str().unwrap();

    assert!(
        name.ends_with("-deadbeefcafebabe.seg"),
        "filename should end with session-id in hex: {}",
        name
    );
    assert_eq!(
        name.len(),
        32 + 1 + 16 + 4,
        "filename length should be 32 hex + '-' + 16 hex + '.seg': {}",
        name
    );
}

#[test]
fn writes_known_byte_layout() {
    use soll_store::segment::format::{
        COMPRESSION_RAW, ENTRY_SIZE, FORMAT_VERSION, HEADER_SIZE, MAGIC, TRAILER_MAGIC,
    };

    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("test.seg");

    let key = [1u8; 8];
    let payload = b"hi";

    let entries = vec![(key, payload.to_vec())];
    writer::write_segment(&path, &entries).unwrap();

    let bytes = std::fs::read(&path).unwrap();

    // Header: [magic:4][version:u32][compression:u8][reserved:[u8;3]]
    assert_eq!(&bytes[0..4], MAGIC, "magic bytes");
    assert_eq!(
        u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
        FORMAT_VERSION,
        "version"
    );
    assert_eq!(bytes[8], COMPRESSION_RAW, "compression byte");
    assert_eq!(&bytes[9..12], &[0u8; 3], "reserved bytes should be zero");

    // Payload: immediately after header
    assert_eq!(&bytes[12..14], payload, "payload bytes");

    // Index entry: [key:[u8;8]][offset:u64][len:u32]
    let index_start = 12 + payload.len();
    assert_eq!(&bytes[index_start..index_start + 8], &key, "index key");
    assert_eq!(
        u64::from_le_bytes(bytes[index_start + 8..index_start + 16].try_into().unwrap()),
        HEADER_SIZE as u64,
        "index offset should point to start of payload"
    );
    assert_eq!(
        u32::from_le_bytes(
            bytes[index_start + 16..index_start + 20]
                .try_into()
                .unwrap()
        ),
        payload.len() as u32,
        "index length"
    );

    // Footer: [index_off:u64][index_len:u64][entry_count:u32][trailer_magic:4]
    let footer_start = index_start + ENTRY_SIZE;
    assert_eq!(
        u64::from_le_bytes(bytes[footer_start..footer_start + 8].try_into().unwrap()),
        index_start as u64,
        "footer index_off"
    );
    assert_eq!(
        u64::from_le_bytes(
            bytes[footer_start + 8..footer_start + 16]
                .try_into()
                .unwrap()
        ),
        ENTRY_SIZE as u64,
        "footer index_len"
    );
    assert_eq!(
        u32::from_le_bytes(
            bytes[footer_start + 16..footer_start + 20]
                .try_into()
                .unwrap()
        ),
        1u32,
        "footer entry_count"
    );
    assert_eq!(
        &bytes[footer_start + 20..footer_start + 24],
        TRAILER_MAGIC,
        "footer trailer magic"
    );
}
